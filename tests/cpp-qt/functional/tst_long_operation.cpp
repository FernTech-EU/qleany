// Functional tests for the generated LongOperationManager: how an operation
// ends, with or without a cancel request, and what a caller polling or
// listening is told.
//
// Every operation here is held open by a semaphore, never by a sleep, so
// "the cancel came while it ran" is a fact of the test and not a race.
#include <QCoreApplication>
#include <QScopeGuard>
#include <QSemaphore>
#include <QSignalSpy>
#include <QTest>
#include <QDeadlineTimer>
#include <QThread>
#include <QThreadPool>

#include <stdexcept>

#include "long_operation/long_operation_manager.h"

using namespace Qt::StringLiterals;
namespace LO = FullCppQtApp::Common::LongOperation;
using Status = LO::OperationOutcome::Status;

namespace
{

constexpr int kTimeoutMs = 5000;

/// What a GatedOperation does once released.
enum class Then
{
    Return,             ///< returns {"value": 7}, whatever was asked of it
    ThrowIfCancelled,   ///< throws when a cancel was requested, returns otherwise
    ThrowNested,        ///< throws "export" over a nested "disk full"
    ThrowPastNoReturn,  ///< throws "write" over "disk full", marked past the point of no return
    ThrowNonStd,        ///< throws an int
    ReportThenThrowIfCancelled, ///< reports progress, then as ThrowIfCancelled
    ThrowNonStdIfCancelled,     ///< throws an int when a cancel was requested
    ThrowNestedOverMark,        ///< throws "outer" over a marked "disk full"
    ThrowNewPastNoReturn,       ///< throwPastNoReturn("short write") outside a handler
    ThrowNewPastNoReturnInHandler, ///< throwPastNoReturn("short write") while handling "disk full"
    RethrowMarkOutsideHandler,  ///< calls rethrowPastNoReturn() with nothing to rethrow
    KeepCallbackAndReturn,      ///< keeps its progress callback, returns
    ThrowNonStdOverStd,         ///< throws a non-std exception nested over "disk full"
    ThrowStdOverNonStd,         ///< throws "export" nested over a non-std exception
};

/// An exception class that is not a std::exception.
struct NotStd
{
};

class GatedOperation : public LO::ILongOperation
{
  public:
    explicit GatedOperation(Then then) : m_then(then)
    {
    }

    QJsonObject execute(std::function<void(LO::OperationProgress)> progressCallback,
                        const std::atomic<bool> &cancelFlag) override
    {
        cancelledOnEntry = cancelFlag.load();
        keptCallback = progressCallback;
        entered.release();
        if (!release.tryAcquire(1, kTimeoutMs))
            throw std::runtime_error("the test never released the operation");

        switch (m_then)
        {
        case Then::Return:
            break;
        case Then::ReportThenThrowIfCancelled:
            progressCallback(LO::OperationProgress{9, 10, u"wrapping up"_s});
            [[fallthrough]];
        case Then::ThrowIfCancelled:
            if (cancelFlag.load())
                throw std::runtime_error("stopped");
            break;
        case Then::ThrowNested:
            try
            {
                throw std::runtime_error("disk full");
            }
            catch (...)
            {
                std::throw_with_nested(std::runtime_error("export"));
            }
        case Then::ThrowPastNoReturn:
            try
            {
                try
                {
                    throw std::runtime_error("disk full");
                }
                catch (...)
                {
                    std::throw_with_nested(std::runtime_error("write"));
                }
            }
            catch (...)
            {
                LO::rethrowPastNoReturn();
            }
        case Then::ThrowNonStd:
            throw 42;
        case Then::ThrowNonStdIfCancelled:
            if (cancelFlag.load())
                throw 42;
            break;
        case Then::ThrowNestedOverMark:
            try
            {
                try
                {
                    throw std::runtime_error("disk full");
                }
                catch (...)
                {
                    LO::rethrowPastNoReturn();
                }
            }
            catch (...)
            {
                std::throw_with_nested(std::runtime_error("outer"));
            }
        case Then::ThrowNewPastNoReturn:
            LO::throwPastNoReturn("short write");
        case Then::ThrowNewPastNoReturnInHandler:
            try
            {
                throw std::runtime_error("disk full");
            }
            catch (const std::exception &)
            {
                LO::throwPastNoReturn("short write");
            }
        case Then::RethrowMarkOutsideHandler:
            LO::rethrowPastNoReturn();
        case Then::KeepCallbackAndReturn:
            break;
        case Then::ThrowNonStdOverStd:
            try
            {
                throw std::runtime_error("disk full");
            }
            catch (...)
            {
                std::throw_with_nested(NotStd{});
            }
        case Then::ThrowStdOverNonStd:
            try
            {
                throw NotStd{};
            }
            catch (...)
            {
                std::throw_with_nested(std::runtime_error("export"));
            }
        }
        return QJsonObject{{u"value"_s, 7}};
    }

    QSemaphore entered;
    QSemaphore release;
    std::atomic<bool> cancelledOnEntry{false};
    /// The progress callback it was given, to report after it has ended.
    std::function<void(LO::OperationProgress)> keptCallback;

  private:
    Then m_then;
};

/// Runs until its cancel flag is set, then stops by throwing.
class UntilCancelled : public LO::ILongOperation
{
  public:
    QJsonObject execute(std::function<void(LO::OperationProgress)>,
                        const std::atomic<bool> &cancelFlag) override
    {
        cancelledOnEntry = cancelFlag.load();
        entered.release();
        QDeadlineTimer deadline(kTimeoutMs);
        while (!cancelFlag.load() && !deadline.hasExpired())
            QThread::msleep(1);
        ended = true;
        throw std::runtime_error("stopped");
    }

    QSemaphore entered;
    std::atomic<bool> cancelledOnEntry{false};
    std::atomic<bool> ended{false};
};

/// The three final signals of one manager, counted.
struct FinalSignals
{
    explicit FinalSignals(LO::LongOperationManager *manager)
        : completed(manager, &LO::LongOperationManager::operationCompleted),
          failed(manager, &LO::LongOperationManager::operationFailed),
          cancelled(manager, &LO::LongOperationManager::operationCancelled),
          progress(manager, &LO::LongOperationManager::progressChanged)
    {
    }

    qsizetype total() const
    {
        return completed.count() + failed.count() + cancelled.count();
    }

    /// Wait for the first final signal, then give the event loop time to
    /// deliver a second one if there were one.
    bool waitForEnd()
    {
        if (!QTest::qWaitFor([this] { return total() > 0; }, kTimeoutMs))
            return false;
        QTest::qWait(50);
        return true;
    }

    QSignalSpy completed;
    QSignalSpy failed;
    QSignalSpy cancelled;
    QSignalSpy progress;
};

} // namespace

class TestLongOperation : public QObject
{
    Q_OBJECT

  private Q_SLOTS:
    void cancelBeforeStart();
    void cancelDuringIsARequestUntilTheOperationStops();
    void cancelTooLateCompletesWithTheResult();
    void cancelAfterTheEndChangesNothing();
    void failureAfterCancelPastTheNoReturnPoint();
    void failureWithoutCancelKeepsItsTextAndCauses();
    void exceptionThatIsNotAStdException();
    void noProgressAfterTheFinalSignal();
    void finishedOperationsAreBounded();
    void cleanupDropsOnlyFinishedOperations();
    void markingTwiceChangesNothing();
    void aMarkUnderAnotherExceptionStillCounts();
    void aNewFailurePastTheNoReturnPoint();
    void aNewFailurePastTheNoReturnPointKeepsTheHandledCause();
    void rethrowingAMarkOutsideAHandlerIsAFailure();
    void anExceptionNotAStdExceptionAfterACancelIsACancellation();
    void aProgressReportAfterTheEndIsDropped();
    void noProgressBeforeTheFirstReport();
    void cleanupFreesItsPlaceInTheRetention();
    void onlyTheIdsIssuedAreForgotten();
    void destroyingTheManagerStopsItsOperationsSilently();
    void theCausesGoOnThroughALinkThatIsNotAStdException();
    void atRetentionOneAQueuedReaderOfTheFirstEndReadsForgotten();
};

void TestLongOperation::cancelBeforeStart()
{
    // One pool thread, held by a blocker: the operation under test is queued
    // and has not started when it is cancelled.
    QThreadPool *pool = QThreadPool::globalInstance();
    const int threads = pool->maxThreadCount();
    pool->setMaxThreadCount(1);
    const auto restorePool = qScopeGuard([pool, threads] { pool->setMaxThreadCount(threads); });

    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto blocker = std::make_shared<GatedOperation>(Then::Return);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowIfCancelled);
    const QString blockerId = manager.startOperation(blocker);
    QVERIFY(blocker->entered.tryAcquire(1, kTimeoutMs));
    const QString id = manager.startOperation(operation);

    QVERIFY(manager.cancelOperation(id));
    QCOMPARE(manager.outcome(id).status, Status::Running);

    blocker->release.release();
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    operation->release.release();
    QVERIFY(QTest::qWaitFor([&] { return signals_.total() == 2; }, kTimeoutMs));
    QTest::qWait(50);

    QVERIFY(operation->cancelledOnEntry.load());
    QCOMPARE(signals_.total(), 2);
    QCOMPARE(signals_.cancelled.count(), 1);
    QCOMPARE(signals_.cancelled.first().at(0).toString(), id);
    QCOMPARE(manager.outcome(id).status, Status::Cancelled);
    QVERIFY(!manager.getResult(id).has_value());
    QCOMPARE(manager.outcome(blockerId).status, Status::Completed);
}

void TestLongOperation::cancelDuringIsARequestUntilTheOperationStops()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowIfCancelled);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));

    QVERIFY(manager.cancelOperation(id));
    QTest::qWait(50);
    // A request only: nothing emitted, still running, no result.
    QCOMPARE(signals_.total(), 0);
    QCOMPARE(manager.outcome(id).status, Status::Running);
    QVERIFY(manager.outcome(id).running());
    QVERIFY(manager.isRunning(id));
    QVERIFY(!manager.getResult(id).has_value());
    manager.cleanupOperation(id);
    QCOMPARE(manager.outcome(id).status, Status::Running);

    operation->release.release();
    QVERIFY(signals_.waitForEnd());
    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.cancelled.count(), 1);
    const LO::OperationOutcome outcome = manager.outcome(id);
    QCOMPARE(outcome.status, Status::Cancelled);
    QVERIFY(outcome.cancelled());
    QVERIFY(outcome.error.isEmpty());
    QVERIFY(!manager.isRunning(id));
    QVERIFY(!manager.getResult(id).has_value());
}

void TestLongOperation::cancelTooLateCompletesWithTheResult()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::Return);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));

    QVERIFY(manager.cancelOperation(id));
    QCOMPARE(manager.outcome(id).status, Status::Running);
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.completed.count(), 1);
    QCOMPARE(signals_.completed.first().at(1).toJsonObject().value(u"value"_s).toInt(), 7);
    QCOMPARE(manager.outcome(id).status, Status::Completed);
    QVERIFY(manager.getResult(id).has_value());
    QCOMPARE(manager.getResult(id)->value(u"value"_s).toInt(), 7);
}

void TestLongOperation::cancelAfterTheEndChangesNothing()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowIfCancelled);
    const QString id = manager.startOperation(operation);
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QVERIFY(!manager.cancelOperation(id));
    QTest::qWait(50);
    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.completed.count(), 1);
    QCOMPARE(manager.outcome(id).status, Status::Completed);
    QCOMPARE(manager.getResult(id)->value(u"value"_s).toInt(), 7);
    QVERIFY(!manager.cancelOperation(u"999"_s));
}

void TestLongOperation::failureAfterCancelPastTheNoReturnPoint()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowPastNoReturn);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));

    QVERIFY(manager.cancelOperation(id));
    QCOMPARE(manager.outcome(id).status, Status::Running);
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.failed.count(), 1);
    // The mark is invisible: the text and causes are the marked exception's.
    QCOMPARE(signals_.failed.first().at(1).toString(), u"write"_s);
    QCOMPARE(signals_.failed.first().at(2).toString(), u"write: disk full"_s);
    const LO::OperationOutcome outcome = manager.outcome(id);
    QCOMPARE(outcome.status, Status::Failed);
    QVERIFY(outcome.failed());
    QCOMPARE(outcome.error, u"write"_s);
    QCOMPARE(outcome.detail, u"write: disk full"_s);
    QVERIFY(!manager.getResult(id).has_value());
}

void TestLongOperation::failureWithoutCancelKeepsItsTextAndCauses()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowNested);
    const QString id = manager.startOperation(operation);
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.failed.count(), 1);
    QCOMPARE(signals_.failed.first().at(0).toString(), id);
    QCOMPARE(signals_.failed.first().at(1).toString(), u"export"_s);
    QCOMPARE(signals_.failed.first().at(2).toString(), u"export: disk full"_s);
    QCOMPARE(manager.outcome(id).status, Status::Failed);
    QCOMPARE(manager.outcome(id).error, u"export"_s);
    QCOMPARE(manager.outcome(id).detail, u"export: disk full"_s);
}

void TestLongOperation::exceptionThatIsNotAStdException()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowNonStd);
    const QString id = manager.startOperation(operation);
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.failed.count(), 1);
    QCOMPARE(manager.outcome(id).status, Status::Failed);
    QCOMPARE(manager.outcome(id).error, u"an exception that is not a std::exception"_s);
    QCOMPARE(manager.outcome(id).detail, manager.outcome(id).error);
}

void TestLongOperation::noProgressAfterTheFinalSignal()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    QList<QString> order;
    connect(&manager, &LO::LongOperationManager::progressChanged, this,
            [&order] { order << u"progress"_s; });
    connect(&manager, &LO::LongOperationManager::operationCancelled, this,
            [&order] { order << u"cancelled"_s; });
    auto operation = std::make_shared<GatedOperation>(Then::ReportThenThrowIfCancelled);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    QVERIFY(manager.cancelOperation(id));
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(order, (QList<QString>{u"progress"_s, u"cancelled"_s}));
    // The progress reported last is still readable after the end.
    QVERIFY(manager.getProgress(id).has_value());
    QCOMPARE(manager.getProgress(id)->current, 9);
}

void TestLongOperation::finishedOperationsAreBounded()
{
    LO::LongOperationManager manager;
    QCOMPARE(manager.finishedRetention(), LO::LongOperationManager::kDefaultFinishedRetention);
    manager.setFinishedRetention(2);
    FinalSignals signals_(&manager);

    QStringList ids;
    for (int i = 0; i < 3; ++i)
    {
        auto operation = std::make_shared<GatedOperation>(Then::Return);
        ids << manager.startOperation(operation);
        operation->release.release();
        QVERIFY(QTest::qWaitFor([&] { return signals_.total() == i + 1; }, kTimeoutMs));
    }

    QCOMPARE(manager.outcome(ids[0]).status, Status::Forgotten);
    QVERIFY(!manager.getResult(ids[0]).has_value());
    QVERIFY(!manager.getProgress(ids[0]).has_value());
    QCOMPARE(manager.outcome(ids[1]).status, Status::Completed);
    QCOMPARE(manager.outcome(ids[2]).status, Status::Completed);
    QCOMPARE(manager.outcome(u"999"_s).status, Status::NotFound);
    QCOMPARE(manager.outcome(u"not-an-id"_s).status, Status::NotFound);

    manager.setFinishedRetention(0); // clamped to 1
    QCOMPARE(manager.finishedRetention(), 1);
    QCOMPARE(manager.outcome(ids[1]).status, Status::Forgotten);
    QCOMPARE(manager.outcome(ids[2]).status, Status::Completed);
}

void TestLongOperation::cleanupDropsOnlyFinishedOperations()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto finished = std::make_shared<GatedOperation>(Then::Return);
    auto running = std::make_shared<GatedOperation>(Then::Return);
    const QString finishedId = manager.startOperation(finished);
    finished->release.release();
    QVERIFY(signals_.waitForEnd());
    const QString runningId = manager.startOperation(running);

    manager.cleanupOperation(finishedId);
    manager.cleanupOperation(runningId);
    QCOMPARE(manager.outcome(finishedId).status, Status::Forgotten);
    QCOMPARE(manager.outcome(runningId).status, Status::Running);

    running->release.release();
    QVERIFY(QTest::qWaitFor([&] { return signals_.total() == 2; }, kTimeoutMs));
    QCOMPARE(manager.outcome(runningId).status, Status::Completed);
}

void TestLongOperation::markingTwiceChangesNothing()
{
    std::exception_ptr marked;
    try
    {
        try
        {
            try
            {
                throw std::runtime_error("disk full");
            }
            catch (...)
            {
                LO::rethrowPastNoReturn();
            }
        }
        catch (...)
        {
            LO::rethrowPastNoReturn();
        }
    }
    catch (const LO::PastNoReturn &e)
    {
        QCOMPARE(QString::fromUtf8(e.what()), u"disk full"_s);
        marked = std::current_exception();
        // Once marked, the carried exception is the original, not a mark.
        QVERIFY(!LO::isPastNoReturn(e.error()));
    }
    QVERIFY(marked);
    QVERIFY(LO::isPastNoReturn(marked));
    QVERIFY(!LO::isPastNoReturn(std::make_exception_ptr(std::runtime_error("x"))));
}

void TestLongOperation::aMarkUnderAnotherExceptionStillCounts()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowNestedOverMark);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    QVERIFY(manager.cancelOperation(id));
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.failed.count(), 1);
    QCOMPARE(manager.outcome(id).error, u"outer"_s);
    QCOMPARE(manager.outcome(id).detail, u"outer: disk full"_s);
}

void TestLongOperation::aNewFailurePastTheNoReturnPoint()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowNewPastNoReturn);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    QVERIFY(manager.cancelOperation(id));
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.failed.count(), 1);
    QCOMPARE(manager.outcome(id).status, Status::Failed);
    QCOMPARE(manager.outcome(id).error, u"short write"_s);
    QCOMPARE(manager.outcome(id).detail, u"short write"_s);
}

void TestLongOperation::aNewFailurePastTheNoReturnPointKeepsTheHandledCause()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowNewPastNoReturnInHandler);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    QVERIFY(manager.cancelOperation(id));
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.failed.count(), 1);
    QCOMPARE(manager.outcome(id).error, u"short write"_s);
    QCOMPARE(manager.outcome(id).detail, u"short write: disk full"_s);
}

void TestLongOperation::rethrowingAMarkOutsideAHandlerIsAFailure()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::RethrowMarkOutsideHandler);
    const QString id = manager.startOperation(operation);
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(manager.outcome(id).status, Status::Failed);
    QCOMPARE(manager.outcome(id).error, u"rethrowPastNoReturn() was called outside a catch handler"_s);
}

void TestLongOperation::anExceptionNotAStdExceptionAfterACancelIsACancellation()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::ThrowNonStdIfCancelled);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    QVERIFY(manager.cancelOperation(id));
    operation->release.release();
    QVERIFY(signals_.waitForEnd());

    QCOMPARE(signals_.total(), 1);
    QCOMPARE(signals_.cancelled.count(), 1);
    QCOMPARE(manager.outcome(id).status, Status::Cancelled);
}

void TestLongOperation::aProgressReportAfterTheEndIsDropped()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::KeepCallbackAndReturn);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    operation->keptCallback(LO::OperationProgress{1, 10, u"first"_s});
    operation->release.release();
    QVERIFY(signals_.waitForEnd());
    QCOMPARE(signals_.progress.count(), 1);

    // Reported after the end, as an operation that handed its callback to a
    // thread of its own may: neither emitted nor stored.
    operation->keptCallback(LO::OperationProgress{5, 10, u"late"_s});
    QTest::qWait(50);
    QCOMPARE(signals_.progress.count(), 1);
    QCOMPARE(manager.getProgress(id)->current, 1);
    QCOMPARE(signals_.total(), 1);
}

void TestLongOperation::noProgressBeforeTheFirstReport()
{
    LO::LongOperationManager manager;
    FinalSignals signals_(&manager);
    auto operation = std::make_shared<GatedOperation>(Then::KeepCallbackAndReturn);
    const QString id = manager.startOperation(operation);
    QVERIFY(operation->entered.tryAcquire(1, kTimeoutMs));
    QVERIFY(!manager.getProgress(id).has_value());
    operation->keptCallback(LO::OperationProgress{2, 4, QString()});
    QVERIFY(QTest::qWaitFor([&] { return manager.getProgress(id).has_value(); }, kTimeoutMs));
    QCOMPARE(manager.getProgress(id)->current, 2);
    operation->release.release();
    QVERIFY(signals_.waitForEnd());
    QCOMPARE(manager.getProgress(id)->current, 2);
}

void TestLongOperation::cleanupFreesItsPlaceInTheRetention()
{
    LO::LongOperationManager manager;
    manager.setFinishedRetention(2);
    FinalSignals signals_(&manager);
    auto finish = [&]() {
        auto operation = std::make_shared<GatedOperation>(Then::Return);
        const QString id = manager.startOperation(operation);
        const qsizetype before = signals_.total();
        operation->release.release();
        return QTest::qWaitFor([&] { return signals_.total() == before + 1; }, kTimeoutMs) ? id : QString();
    };

    const QString first = finish();
    const QString second = finish();
    QVERIFY(!first.isEmpty() && !second.isEmpty());
    manager.cleanupOperation(second);
    // One place is free: a third operation forgets nothing.
    const QString third = finish();
    QVERIFY(!third.isEmpty());
    QCOMPARE(manager.outcome(first).status, Status::Completed);
    QCOMPARE(manager.outcome(second).status, Status::Forgotten);
    QCOMPARE(manager.outcome(third).status, Status::Completed);
}

void TestLongOperation::onlyTheIdsIssuedAreForgotten()
{
    LO::LongOperationManager manager;
    manager.setFinishedRetention(1);
    FinalSignals signals_(&manager);
    for (int i = 0; i < 3; ++i)
    {
        auto operation = std::make_shared<GatedOperation>(Then::Return);
        manager.startOperation(operation);
        operation->release.release();
        QVERIFY(QTest::qWaitFor([&] { return signals_.total() == i + 1; }, kTimeoutMs));
    }
    QCOMPARE(manager.outcome(u"1"_s).status, Status::Forgotten);
    QCOMPARE(manager.outcome(u"2"_s).status, Status::Forgotten);
    QCOMPARE(manager.outcome(u"3"_s).status, Status::Completed);
    for (const QString &id : {u" 1"_s, u"1 "_s, u"+1"_s, u"01"_s, u"0"_s, u"-1"_s, u"4"_s, u"1.0"_s, u""_s, u"0x1"_s})
        QCOMPARE(manager.outcome(id).status, Status::NotFound);
}

void TestLongOperation::destroyingTheManagerStopsItsOperationsSilently()
{
    QThreadPool *pool = QThreadPool::globalInstance();
    const int threads = pool->maxThreadCount();
    pool->setMaxThreadCount(1);
    const auto restorePool = qScopeGuard([pool, threads] { pool->setMaxThreadCount(threads); });

    auto *manager = new LO::LongOperationManager;
    auto running = std::make_shared<UntilCancelled>();
    auto queued = std::make_shared<UntilCancelled>();
    qsizetype emitted = 0;
    auto count = [&emitted] { ++emitted; };
    connect(manager, &LO::LongOperationManager::operationCompleted, this, count);
    connect(manager, &LO::LongOperationManager::operationFailed, this, count);
    connect(manager, &LO::LongOperationManager::operationCancelled, this, count);
    manager->startOperation(running);
    QVERIFY(running->entered.tryAcquire(1, kTimeoutMs));
    manager->startOperation(queued);

    delete manager; // asks both to stop, and waits for them
    QVERIFY(running->ended.load());
    QVERIFY(queued->ended.load());
    QVERIFY(queued->cancelledOnEntry.load());
    QTest::qWait(50);
    QCOMPARE(emitted, 0);
}

void TestLongOperation::theCausesGoOnThroughALinkThatIsNotAStdException()
{
    const QString notStd = u"an exception that is not a std::exception"_s;
    const QList<std::pair<Then, std::pair<QString, QString>>> cases = {
        {Then::ThrowNonStdOverStd, {notStd, notStd + u": disk full"_s}},
        {Then::ThrowStdOverNonStd, {u"export"_s, u"export: "_s + notStd}},
    };
    for (const auto &[then, expected] : cases)
    {
        LO::LongOperationManager manager;
        FinalSignals signals_(&manager);
        auto operation = std::make_shared<GatedOperation>(then);
        const QString id = manager.startOperation(operation);
        operation->release.release();
        QVERIFY(signals_.waitForEnd());
        QCOMPARE(signals_.failed.count(), 1);
        QCOMPARE(manager.outcome(id).error, expected.first);
        QCOMPARE(manager.outcome(id).detail, expected.second);
    }
}

void TestLongOperation::atRetentionOneAQueuedReaderOfTheFirstEndReadsForgotten()
{
    // The contract of the bound at its smallest. A receiver connected
    // directly reads the end its signal announces; one that gets the signal
    // queued reads it later, and two ends later the first is forgotten.
    LO::LongOperationManager manager;
    manager.setFinishedRetention(1);
    QHash<QString, Status> direct, queued;
    connect(&manager, &LO::LongOperationManager::operationCompleted, this,
            [&](const QString &id) { direct.insert(id, manager.outcome(id).status); }, Qt::DirectConnection);
    connect(&manager, &LO::LongOperationManager::operationCompleted, this,
            [&](const QString &id) { queued.insert(id, manager.outcome(id).status); }, Qt::QueuedConnection);

    // Both workers end, in this order, before the manager's thread handles
    // either end: no event is processed until the wait below.
    auto first = std::make_shared<GatedOperation>(Then::Return);
    const QString firstId = manager.startOperation(first);
    first->release.release();
    QVERIFY(QThreadPool::globalInstance()->waitForDone(kTimeoutMs));
    auto second = std::make_shared<GatedOperation>(Then::Return);
    const QString secondId = manager.startOperation(second);
    second->release.release();
    QVERIFY(QThreadPool::globalInstance()->waitForDone(kTimeoutMs));
    QVERIFY(QTest::qWaitFor([&] { return queued.size() == 2; }, kTimeoutMs));

    QCOMPARE(direct.value(firstId), Status::Completed);
    QCOMPARE(direct.value(secondId), Status::Completed);
    QCOMPARE(queued.value(firstId), Status::Forgotten);
    QCOMPARE(queued.value(secondId), Status::Completed);
}

QTEST_MAIN(TestLongOperation)
#include "tst_long_operation.moc"
