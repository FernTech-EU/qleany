// Functional tests for Undo/Redo snapshot/restore system
// Builds a moderately-filled entity tree (Root → Workspace → Project → Tasks/Tags)
// and verifies that undo/redo correctly restores entities and relationships.
#include <QCoreApplication>
#include <QFile>
#include <QRandomGenerator>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSignalSpy>
#include <QSqlDatabase>
#include <QSqlError>
#include <QSqlQuery>
#include <QTest>
#include <QUuid>
#include <QCoro/QCoroTask>
#include <QCoro/QCoroTest>

#include "database/db_context.h"
#include "direct_access/converter_registration.h"
#include "direct_access/event_registry.h"
#include "long_operation/long_operation_manager.h"
#include "service_locator.h"
#include "undo_redo/undo_redo_system.h"

#include "root/dtos.h"
#include "root/root_controller.h"
#include "workspace/dtos.h"
#include "workspace/workspace_controller.h"
#include "project/dtos.h"
#include "project/project_controller.h"
#include "task/dtos.h"
#include "task/task_controller.h"
#include "tag/dtos.h"
#include "tag/tag_controller.h"
#include "comment/dtos.h"
#include "comment/comment_controller.h"
#include "category/dtos.h"
#include "category/category_controller.h"
#include "team_member/dtos.h"
#include "team_member/team_member_controller.h"
#include "system/dtos.h"
#include "system/system_controller.h"
#include "project_settings/dtos.h"
#include "project_settings/project_settings_controller.h"
#include "task/models/single_task.h"
#include "workspace/models/workspace_projects_list_model.h"
#include <cmath>
#include <limits>

using namespace Qt::StringLiterals;
namespace DA = FullCppQtApp::DirectAccess;

class TestUndoRedo : public QObject
{
    Q_OBJECT

  private Q_SLOTS:
    void initTestCase();
    void cleanupTestCase();
    void init();
    void cleanup();

    // Basic undo/redo
    void testUndoCreateTask();
    void testRedoCreateTask();
    void testUndoRemoveTask();
    void testUndoUpdateTask();

    // updateWithRelationships undo/redo
    void testUndoUpdateWithRelationships();

    // Relationship undo/redo
    void testUndoSetRelationshipIds();
    void testUndoMoveRelationshipIds();

    // Cascade delete undo — snapshot/restore of entity tree
    void testUndoCascadeRemoveProject();

    // Multiple operations
    void testMultipleUndoRedo();

    // State queries
    void testCanUndoCanRedo();
    void testUndoRedoStackCount();

    // Full tree snapshot/restore
    void testFullTreeSnapshotRestore();

    // A restore never leaves a to-one reference holding two ids
    void testUndoRemoveRestoresManyToOneReference();
    void testUndoRemoveKeepsManyToOneReferenceWrittenSince();
    void testUndoRemoveKeepsOneToOneReferenceWrittenSince();
    void testUndoRemoveDoesNotTakeBackOneToOneTargetHeldSince();
    void testUndoRemoveOfOneToOneChildFailsWhileItsPlaceIsTaken();
    void testUndoRemoveOfRequiredOneToOneChildFailsWhileItsPlaceIsTaken();

    // A move's undo and redo act on the list as it is
    void testRedoMoveKeepsItemAddedSinceTheUndo();
    void testUndoMoveKeepsItemAddedSinceTheMove();
    void testUndoAndRedoMoveSkipItemRemovedSince();
    void testUndoOfRedoneMoveReturnsToTheOrderTheRedoFound();

    // Removing a target tells the rows that pointed at it
    void testRemovingTargetAnnouncesReferrers();
    void testRemovingTargetAnnouncesListReferrers();
    void testRemovingTargetAnnouncesOneToOneReferrer();
    void testRemovingTargetAnnouncesOneToManyReferrer();

    // A restore writes only what an ordinary write could
    void testUndoRemoveDropsTargetsRemovedSince();
    void testUndoRemoveLeavesReferrerRemovedSinceAlone();
    void testUndoRemoveLeavesExclusiveReferrerRemovedSinceAlone();
    void testUndoRemoveFailsWhileTheOwnerIsGone();
    void testUndoRemoveAnnouncesOnlyTheReferrersItChanged();

    // Lists
    void testUndoRemovePutsChildBackWhereItWas();
    void testMoveThatChangesNothingAnnouncesNothing();

    // The undo of an update and of a relationship write
    void testUndoUpdateDoesNotBringBackRowRemovedSince();
    void testUndoRelationshipWriteNamesNoTargetRemovedSince();
    void testUndoRelationshipWriteOfRowRemovedSinceWritesNothing();

    // The scenarios of tests/shared/ordered_list_scenarios.json, which the Rust
    // functional suite runs too: both must give the same list at every step
    void testSharedOrderedListScenarios_data();
    void testSharedOrderedListScenarios();

    // Undo and redo of a move are inverses, whatever another stack does
    void testMoveUndoRedoAreInverses();

    // Every write names only rows that exist
    void testUpdateWithRelationshipsRefusesMissingToOneTarget();
    void testUpdateWithRelationshipsRefusesMissingListTarget();
    void testCreateRefusesMissingTarget();
    void testCreateAcceptsRequiredToOneFieldNotGivenYet();
    void testUndoUpdateWithRelationshipsFailsWhileOldTargetIsGone();
    void testRedoUpdateWithRelationshipsFailsWhileTargetIsGone();

    // A move of ids the list does not hold
    void testMoveRequiresDistinctMembersOfTheList();

    // A statement that fails during a restore fails the command
    void testUndoRemoveFailsWhenAJunctionRowCannotBeWritten();
    void testUndoRemoveFailsWhenThePlaceCannotBeRead();
    void testOrderedListWriteFailsWhenItsTableCannotBeWritten();
    void testCreateFailsWhenItsTableCannotBeWritten();
    void testUpdateFailsWhenItsTableCannotBeRead();
    void testOneToOneWriteFailsWhenItsTableCannotBeWritten();
    void testManyToOneWriteFailsWhenItsTableCannotBeWritten();
    void testOneToManyWriteFailsWhenItsTableCannotBeWritten();
    void testManyToManyWriteFailsWhenItsTableCannotBeWritten();
    void testSavepointStatementThatFailsThrows();

    // A write that changed nothing
    void testRelationshipWriteThatChangedNothingHasNothingToUndo();

    // 0 names no row, in a self-referential list too
    void testCreateRefusesZeroInSelfReferentialList();

    // The savepoint helpers refuse what they cannot do
    void testSavepointHelpersRefuseWhatTheyCannotDo();

    // A float is the same value when its bits are
    void testSingleEntityTellsSignedZerosApartAndNaNsNot();
    void testListModelSetDataOfFloatListTellsSignedZerosApartAndNaNsNot();

    // A write that changed nothing leaves the redo branch alone
    void testWriteThatChangedNothingKeepsTheRedoBranch();

    // Two writes on one stack, the second asked while the first is in flight
    void testConcurrentWritesThatChangedNothingKeepTheRedoBranch();
    void testConcurrentWriteThatChangesIsRecordedAlone();

  private:
    // Scaffold: Root → Workspace → Project (ready for tasks/tags)
    struct Scaffold
    {
        int rootId = 0;
        int workspaceId = 0;
        int projectId = 0;
    };

    Scaffold createScaffold();
    int createTask(int projectId, const QString &title);
    int createTag(int workspaceId, const QString &name, const QString &color);
    int createCategory(int workspaceId, const QString &name);
    int createTeamMember(int workspaceId, const QString &name);
    int createProject(int workspaceId, const QString &title);
    void undoExpectingFailure();
    void redoExpectingFailure();
    void doUndo();
    void doRedo();
    QList<int> projectTasks(int projectId);
    QList<int> taskCategory(int taskId);
    QList<int> projectLead(int projectId);

    DA::Root::RootController *m_rootCtrl = nullptr;
    DA::Workspace::WorkspaceController *m_wsCtrl = nullptr;
    DA::Project::ProjectController *m_projCtrl = nullptr;
    DA::Task::TaskController *m_taskCtrl = nullptr;
    DA::Tag::TagController *m_tagCtrl = nullptr;
    DA::Comment::CommentController *m_commentCtrl = nullptr;
    DA::Category::CategoryController *m_categoryCtrl = nullptr;
    DA::TeamMember::TeamMemberController *m_memberCtrl = nullptr;
    // The same controllers on another undo stack: what they write is not on
    // the stack the tests undo and redo.
    DA::Task::TaskController *m_otherTaskCtrl = nullptr;
    DA::Project::ProjectController *m_otherProjCtrl = nullptr;
    FullCppQtApp::Common::DirectAccess::EventRegistry *m_eventRegistry = nullptr;
    FullCppQtApp::Common::Database::DbContext *m_dbContext = nullptr;
    // Rename a table of the store, from a connection of the test's own: what any statement that
    // names it does next fails, as a statement can fail on a full disk or a locked file.
    void renameTable(const QString &from, const QString &to);
    // Run `write` with `table` renamed: the write must fail (an error is published and nothing
    // reaches the stack), and `events` must have received nothing.
    template <typename Write> void expectWriteFailsWithout(const QString &table, QSignalSpy &events, Write write);

    FullCppQtApp::Common::UndoRedo::UndoRedoSystem *m_undoRedoSystem = nullptr;
    FullCppQtApp::Common::UndoRedo::UndoRedoManager *m_manager = nullptr;
};

void TestUndoRedo::initTestCase()
{
    FullCppQtApp::Common::DirectAccess::registerConverters();

    auto *locator = new FullCppQtApp::Common::ServiceLocator(this);
    m_dbContext = new FullCppQtApp::Common::Database::DbContext(this);
    locator->setDbContext(m_dbContext);
    m_eventRegistry = new FullCppQtApp::Common::DirectAccess::EventRegistry(this);
    locator->setEventRegistry(m_eventRegistry);
    locator->setFeatureEventRegistry(new FullCppQtApp::Common::Features::FeatureEventRegistry(this));
    m_undoRedoSystem = new FullCppQtApp::Common::UndoRedo::UndoRedoSystem(this);
    locator->setUndoRedoSystem(m_undoRedoSystem);
    locator->setLongOperationManager(new FullCppQtApp::Common::LongOperation::LongOperationManager(this));
    FullCppQtApp::Common::ServiceLocator::setInstance(locator);

    m_manager = m_undoRedoSystem->manager();
}

void TestUndoRedo::cleanupTestCase()
{
    m_undoRedoSystem->shutdown();
}

void TestUndoRedo::init()
{
    m_rootCtrl = new DA::Root::RootController(this);
    m_wsCtrl = new DA::Workspace::WorkspaceController(this);
    m_projCtrl = new DA::Project::ProjectController(this);
    m_taskCtrl = new DA::Task::TaskController(this);
    m_tagCtrl = new DA::Tag::TagController(this);
    m_commentCtrl = new DA::Comment::CommentController(this);
    m_categoryCtrl = new DA::Category::CategoryController(this);
    m_memberCtrl = new DA::TeamMember::TeamMemberController(this);
    m_otherTaskCtrl = new DA::Task::TaskController(this, 1);
    m_otherProjCtrl = new DA::Project::ProjectController(this, 1);

    // Clear all undo/redo stacks between tests
    m_manager->clearAllStacks();
}

void TestUndoRedo::cleanup()
{
    delete m_rootCtrl;
    m_rootCtrl = nullptr;
    delete m_wsCtrl;
    m_wsCtrl = nullptr;
    delete m_projCtrl;
    m_projCtrl = nullptr;
    delete m_taskCtrl;
    m_taskCtrl = nullptr;
    delete m_tagCtrl;
    m_tagCtrl = nullptr;
    delete m_commentCtrl;
    m_commentCtrl = nullptr;
    delete m_categoryCtrl;
    m_categoryCtrl = nullptr;
    delete m_memberCtrl;
    m_memberCtrl = nullptr;
    delete m_otherTaskCtrl;
    m_otherTaskCtrl = nullptr;
    delete m_otherProjCtrl;
    m_otherProjCtrl = nullptr;
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

TestUndoRedo::Scaffold TestUndoRedo::createScaffold()
{
    Scaffold s;

    // Root (orphan, non-undoable)
    auto roots =
        QCoro::waitFor(m_rootCtrl->createOrphans({DA::Root::RootController::getCreateDto()}));
    s.rootId = roots.first().id;

    // Workspace (child of Root)
    DA::Workspace::CreateWorkspaceDto wsDto;
    auto workspaces = QCoro::waitFor(m_wsCtrl->create({wsDto}, s.rootId));
    s.workspaceId = workspaces.first().id;

    // Project (child of Workspace)
    DA::Project::CreateProjectDto projDto;
    projDto.title = u"TestProject"_s;
    projDto.uuid = QUuid::createUuid();
    projDto.deadline = QDateTime::currentDateTimeUtc();
    auto projects = QCoro::waitFor(m_projCtrl->create({projDto}, s.workspaceId));
    s.projectId = projects.first().id;

    return s;
}

int TestUndoRedo::createTask(int projectId, const QString &title)
{
    DA::Task::CreateTaskDto dto;
    dto.title = title;
    dto.dueDate = QDateTime::currentDateTimeUtc();
    auto tasks = QCoro::waitFor(m_taskCtrl->create({dto}, projectId));
    return tasks.first().id;
}

int TestUndoRedo::createTag(int workspaceId, const QString &name, const QString &color)
{
    DA::Tag::CreateTagDto dto;
    dto.name = name;
    dto.color = color;
    auto tags = QCoro::waitFor(m_tagCtrl->create({dto}, workspaceId));
    return tags.first().id;
}

void TestUndoRedo::doUndo()
{
    QVERIFY(m_manager->canUndo(0));
    QSignalSpy spy(m_manager, &FullCppQtApp::Common::UndoRedo::UndoRedoManager::commandFinished);
    m_manager->undo(0);
    QTRY_VERIFY_WITH_TIMEOUT(spy.count() >= 1, 5000);
    QVERIFY(spy.first().first().toBool()); // success == true
}

void TestUndoRedo::doRedo()
{
    QVERIFY(m_manager->canRedo(0));
    QSignalSpy spy(m_manager, &FullCppQtApp::Common::UndoRedo::UndoRedoManager::commandFinished);
    m_manager->redo(0);
    QTRY_VERIFY_WITH_TIMEOUT(spy.count() >= 1, 5000);
    QVERIFY(spy.first().first().toBool()); // success == true
}

// ---------------------------------------------------------------------------
// testUndoCreateTask: create → undo → task gone
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoCreateTask()
{
    auto s = createScaffold();
    int taskId = createTask(s.projectId, u"UndoMe"_s);

    // Task exists
    auto fetched = QCoro::waitFor(m_taskCtrl->get({taskId}));
    QCOMPARE(fetched.size(), 1);

    // Undo the create
    doUndo();

    // Task should be gone
    auto afterUndo = QCoro::waitFor(m_taskCtrl->get({taskId}));
    QVERIFY(afterUndo.isEmpty());

    // Relationship should also be cleaned up
    auto relIds = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QVERIFY(!relIds.contains(taskId));
}

// ---------------------------------------------------------------------------
// testRedoCreateTask: create → undo → redo → task back
// ---------------------------------------------------------------------------

void TestUndoRedo::testRedoCreateTask()
{
    auto s = createScaffold();
    int taskId = createTask(s.projectId, u"RedoMe"_s);

    doUndo();

    // Task gone
    auto afterUndo = QCoro::waitFor(m_taskCtrl->get({taskId}));
    QVERIFY(afterUndo.isEmpty());

    // Redo
    doRedo();

    // Task should be restored (may have a different ID after snapshot restore)
    auto relIds = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QVERIFY(!relIds.isEmpty());

    // Fetch the restored task and verify title
    auto restored = QCoro::waitFor(m_taskCtrl->get(relIds));
    QVERIFY(!restored.isEmpty());
    QCOMPARE(restored.first().title, u"RedoMe"_s);
}

// ---------------------------------------------------------------------------
// testUndoRemoveTask: create → remove → undo → task restored
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoRemoveTask()
{
    auto s = createScaffold();
    int taskId = createTask(s.projectId, u"RemoveAndRestore"_s);

    // Remove
    auto removed = QCoro::waitFor(m_taskCtrl->remove({taskId}));
    QCOMPARE(removed.size(), 1);

    // Verify gone
    auto afterRemove = QCoro::waitFor(m_taskCtrl->get({taskId}));
    QVERIFY(afterRemove.isEmpty());

    // Undo the remove — snapshot should restore the task
    doUndo();

    // Task should be back (may have same ID due to snapshot restore)
    auto afterUndo = QCoro::waitFor(m_taskCtrl->get({taskId}));
    QCOMPARE(afterUndo.size(), 1);
    QCOMPARE(afterUndo.first().title, u"RemoveAndRestore"_s);

    // Relationship should also be restored
    auto relIds = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QVERIFY(relIds.contains(taskId));
}

// ---------------------------------------------------------------------------
// testUndoUpdateTask: create → update → undo → original values
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoUpdateTask()
{
    auto s = createScaffold();
    int taskId = createTask(s.projectId, u"OriginalTitle"_s);

    // Update the task
    auto fetched = QCoro::waitFor(m_taskCtrl->get({taskId}));
    auto dto = fetched.first();
    DA::Task::UpdateTaskDto updateDto;
    updateDto.id = dto.id;
    updateDto.createdAt = dto.createdAt;
    updateDto.updatedAt = dto.updatedAt;
    updateDto.title = u"UpdatedTitle"_s;
    updateDto.content = u"UpdatedContent"_s;
    updateDto.isDone = dto.isDone;
    updateDto.dueDate = dto.dueDate;
    updateDto.weight = dto.weight;
    updateDto.effortPoints = dto.effortPoints;
    updateDto.difficulty = dto.difficulty;
    auto updated = QCoro::waitFor(m_taskCtrl->update({updateDto}));
    QCOMPARE(updated.first().title, u"UpdatedTitle"_s);

    // Undo the update
    doUndo();

    // Original values should be restored
    auto afterUndo = QCoro::waitFor(m_taskCtrl->get({taskId}));
    QCOMPARE(afterUndo.size(), 1);
    QCOMPARE(afterUndo.first().title, u"OriginalTitle"_s);
}

// ---------------------------------------------------------------------------
// testUndoUpdateWithRelationships: update scalars + tags → undo → both restored
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoUpdateWithRelationships()
{
    auto s = createScaffold();
    int taskId = createTask(s.projectId, u"Original"_s);
    int t1 = createTag(s.workspaceId, u"TagA"_s, u"#000"_s);
    int t2 = createTag(s.workspaceId, u"TagB"_s, u"#FFF"_s);

    // Set initial tag
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(
        taskId, DA::Task::TaskRelationshipField::Tags, QList<int>{t1}));

    // Update both scalar and tags via updateWithRelationships
    auto fetched = QCoro::waitFor(m_taskCtrl->get(QList<int>{taskId}));
    auto dto = fetched.first();
    dto.title = u"Changed"_s;
    dto.tags = QList<int>{t1, t2};
    QCoro::waitFor(m_taskCtrl->updateWithRelationships(QList<DA::Task::TaskDto>{dto}));

    // Verify
    auto after = QCoro::waitFor(m_taskCtrl->get(QList<int>{taskId}));
    QCOMPARE(after.first().title, u"Changed"_s);
    QCOMPARE(after.first().tags, (QList<int>{t1, t2}));

    // Undo
    doUndo();

    auto restored = QCoro::waitFor(m_taskCtrl->get(QList<int>{taskId}));
    QCOMPARE(restored.first().title, u"Original"_s);
    QCOMPARE(restored.first().tags, QList<int>{t1});

    // Redo
    doRedo();

    auto redone = QCoro::waitFor(m_taskCtrl->get(QList<int>{taskId}));
    QCOMPARE(redone.first().title, u"Changed"_s);
    QCOMPARE(redone.first().tags, (QList<int>{t1, t2}));
}

// ---------------------------------------------------------------------------
// testUndoSetRelationshipIds: set tags on project → undo → tags unset
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoSetRelationshipIds()
{
    auto s = createScaffold();
    int tagA = createTag(s.workspaceId, u"TagA"_s, u"#AA0000"_s);
    int tagB = createTag(s.workspaceId, u"TagB"_s, u"#00BB00"_s);

    // Set tags on project
    QCoro::waitFor(m_projCtrl->setRelationshipIds(
        s.projectId, DA::Project::ProjectRelationshipField::Tags, {tagA, tagB}));

    // Verify
    auto relIds = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tags));
    QCOMPARE(relIds.size(), 2);

    // Undo
    doUndo();

    // Tags should be unset
    auto afterUndo = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tags));
    QVERIFY(afterUndo.isEmpty());
}

// ---------------------------------------------------------------------------
// testUndoMoveRelationshipIds: reorder tasks → undo → original order
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoMoveRelationshipIds()
{
    auto s = createScaffold();
    int idA = createTask(s.projectId, u"TaskA"_s);
    int idB = createTask(s.projectId, u"TaskB"_s);
    int idC = createTask(s.projectId, u"TaskC"_s);

    // Original order: A, B, C
    auto origOrder = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QCOMPARE(origOrder, QList<int>({idA, idB, idC}));

    // Move C to front
    QCoro::waitFor(m_projCtrl->moveRelationshipIds(
        s.projectId, DA::Project::ProjectRelationshipField::Tasks, {idC}, 0));

    auto afterMove = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QCOMPARE(afterMove, QList<int>({idC, idA, idB}));

    // Undo
    doUndo();

    // Original order restored
    auto afterUndo = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QCOMPARE(afterUndo, QList<int>({idA, idB, idC}));
}

// ---------------------------------------------------------------------------
// testUndoCascadeRemoveProject: remove project with tasks → undo → all restored
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoCascadeRemoveProject()
{
    auto s = createScaffold();
    int idA = createTask(s.projectId, u"CascadeA"_s);
    int idB = createTask(s.projectId, u"CascadeB"_s);

    // Add a comment to taskA (deeper in the tree)
    DA::Comment::CreateCommentDto commentDto;
    commentDto.text = u"Important comment"_s;
    commentDto.authorName = u"Tester"_s;
    auto comments = QCoro::waitFor(m_commentCtrl->create({commentDto}, idA));
    int commentId = comments.first().id;

    // Remove the project — should cascade-delete tasks and comments
    auto removed = QCoro::waitFor(m_projCtrl->remove({s.projectId}));
    QCOMPARE(removed.size(), 1);

    // Everything gone
    QVERIFY(QCoro::waitFor(m_projCtrl->get({s.projectId})).isEmpty());
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({idA})).isEmpty());
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({idB})).isEmpty());
    QVERIFY(QCoro::waitFor(m_commentCtrl->get({commentId})).isEmpty());

    // Undo the remove — snapshot should restore entire subtree
    doUndo();

    // Project restored
    auto projAfter = QCoro::waitFor(m_projCtrl->get({s.projectId}));
    QCOMPARE(projAfter.size(), 1);
    QCOMPARE(projAfter.first().title, u"TestProject"_s);

    // Tasks restored
    auto taskA = QCoro::waitFor(m_taskCtrl->get({idA}));
    QCOMPARE(taskA.size(), 1);
    QCOMPARE(taskA.first().title, u"CascadeA"_s);

    auto taskB = QCoro::waitFor(m_taskCtrl->get({idB}));
    QCOMPARE(taskB.size(), 1);
    QCOMPARE(taskB.first().title, u"CascadeB"_s);

    // Comment restored
    auto commentAfter = QCoro::waitFor(m_commentCtrl->get({commentId}));
    QCOMPARE(commentAfter.size(), 1);
    QCOMPARE(commentAfter.first().text, u"Important comment"_s);

    // Relationships restored
    auto taskRels = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QVERIFY(taskRels.contains(idA));
    QVERIFY(taskRels.contains(idB));

    auto commentRels = QCoro::waitFor(
        m_taskCtrl->getRelationshipIds(idA, DA::Task::TaskRelationshipField::Comments));
    QVERIFY(commentRels.contains(commentId));
}

// ---------------------------------------------------------------------------
// testMultipleUndoRedo: multiple ops → undo all → redo all
// ---------------------------------------------------------------------------

void TestUndoRedo::testMultipleUndoRedo()
{
    auto s = createScaffold();

    // Op 1: create task A
    int idA = createTask(s.projectId, u"MultiA"_s);
    // Op 2: create task B
    int idB = createTask(s.projectId, u"MultiB"_s);
    // Op 3: update task A
    auto fetched = QCoro::waitFor(m_taskCtrl->get({idA}));
    auto dto = fetched.first();
    DA::Task::UpdateTaskDto updateDto;
    updateDto.id = dto.id;
    updateDto.createdAt = dto.createdAt;
    updateDto.updatedAt = dto.updatedAt;
    updateDto.title = u"MultiA_Updated"_s;
    updateDto.content = dto.content;
    updateDto.isDone = dto.isDone;
    updateDto.dueDate = dto.dueDate;
    updateDto.weight = dto.weight;
    updateDto.effortPoints = dto.effortPoints;
    updateDto.difficulty = dto.difficulty;
    QCoro::waitFor(m_taskCtrl->update({updateDto}));

    // Verify current state
    auto taskA = QCoro::waitFor(m_taskCtrl->get({idA}));
    QCOMPARE(taskA.first().title, u"MultiA_Updated"_s);

    // Undo op 3 (update)
    doUndo();
    taskA = QCoro::waitFor(m_taskCtrl->get({idA}));
    QCOMPARE(taskA.first().title, u"MultiA"_s);

    // Undo op 2 (create B)
    doUndo();
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({idB})).isEmpty());

    // Undo op 1 (create A)
    doUndo();
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({idA})).isEmpty());

    // Redo op 1 (create A)
    doRedo();
    auto relIds = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QVERIFY(!relIds.isEmpty());
    auto restoredA = QCoro::waitFor(m_taskCtrl->get(relIds));
    QVERIFY(!restoredA.isEmpty());
    QCOMPARE(restoredA.first().title, u"MultiA"_s);

    // Redo op 2 (create B)
    doRedo();
    relIds = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QCOMPARE(relIds.size(), 2);

    // Redo op 3 (update A title)
    doRedo();
    // After redo, the first task in relIds with title MultiA_Updated should exist
    auto allTasks = QCoro::waitFor(m_taskCtrl->get(relIds));
    bool foundUpdated = false;
    for (const auto &t : allTasks)
    {
        if (t.title == u"MultiA_Updated"_s)
        {
            foundUpdated = true;
            break;
        }
    }
    QVERIFY(foundUpdated);
}

// ---------------------------------------------------------------------------
// testCanUndoCanRedo: verify state transitions
// ---------------------------------------------------------------------------

void TestUndoRedo::testCanUndoCanRedo()
{
    auto s = createScaffold();

    // Scaffold uses non-undoable root create, but workspace/project are undoable
    // After scaffold, there should be undoable commands on the stack
    // (workspace create and project create go through undoable path)

    // Let's start fresh with a clear stack and create a task
    m_manager->clearAllStacks();

    QVERIFY(!m_manager->canUndo(0));
    QVERIFY(!m_manager->canRedo(0));

    createTask(s.projectId, u"StateTest"_s);

    QVERIFY(m_manager->canUndo(0));
    QVERIFY(!m_manager->canRedo(0));

    doUndo();

    QVERIFY(!m_manager->canUndo(0));
    QVERIFY(m_manager->canRedo(0));

    doRedo();

    QVERIFY(m_manager->canUndo(0));
    QVERIFY(!m_manager->canRedo(0));
}

// ---------------------------------------------------------------------------
// testUndoRedoStackCount
// ---------------------------------------------------------------------------

void TestUndoRedo::testUndoRedoStackCount()
{
    auto s = createScaffold();
    m_manager->clearAllStacks();

    QCOMPARE(m_manager->undoCount(0), 0);
    QCOMPARE(m_manager->redoCount(0), 0);

    createTask(s.projectId, u"Count1"_s);
    QCOMPARE(m_manager->undoCount(0), 1);

    createTask(s.projectId, u"Count2"_s);
    QCOMPARE(m_manager->undoCount(0), 2);

    doUndo();
    QCOMPARE(m_manager->undoCount(0), 1);
    QCOMPARE(m_manager->redoCount(0), 1);

    doUndo();
    QCOMPARE(m_manager->undoCount(0), 0);
    QCOMPARE(m_manager->redoCount(0), 2);
}

// ---------------------------------------------------------------------------
// testFullTreeSnapshotRestore: build a rich tree, remove root's workspace,
// undo, and verify the entire tree is reconstructed.
// ---------------------------------------------------------------------------

void TestUndoRedo::testFullTreeSnapshotRestore()
{
    auto s = createScaffold();

    // Create tags in workspace
    int tagA = createTag(s.workspaceId, u"Priority"_s, u"#FF0000"_s);
    int tagB = createTag(s.workspaceId, u"Feature"_s, u"#00FF00"_s);

    // Create tasks in project
    int task1 = createTask(s.projectId, u"Implement login"_s);
    int task2 = createTask(s.projectId, u"Write tests"_s);
    int task3 = createTask(s.projectId, u"Deploy"_s);

    // Set tags on project (weak many-to-many relationship)
    QCoro::waitFor(m_projCtrl->setRelationshipIds(
        s.projectId, DA::Project::ProjectRelationshipField::Tags, {tagA, tagB}));

    // Set tags on task1 (weak many-to-many)
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(
        task1, DA::Task::TaskRelationshipField::Tags, {tagA}));

    // Add comment to task2
    DA::Comment::CreateCommentDto commentDto;
    commentDto.text = u"Needs more coverage"_s;
    commentDto.authorName = u"Reviewer"_s;
    auto comments = QCoro::waitFor(m_commentCtrl->create({commentDto}, task2));
    int commentId = comments.first().id;

    // Clear stack so only the next operation is undoable
    m_manager->clearAllStacks();

    // Remove the project — cascades to tasks, comments
    auto removed = QCoro::waitFor(m_projCtrl->remove({s.projectId}));
    QCOMPARE(removed.size(), 1);

    // Everything under project is gone
    QVERIFY(QCoro::waitFor(m_projCtrl->get({s.projectId})).isEmpty());
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({task1, task2, task3})).isEmpty());
    QVERIFY(QCoro::waitFor(m_commentCtrl->get({commentId})).isEmpty());

    // Tags still exist (weak relationship — not cascade-deleted)
    QCOMPARE(QCoro::waitFor(m_tagCtrl->get({tagA})).size(), 1);
    QCOMPARE(QCoro::waitFor(m_tagCtrl->get({tagB})).size(), 1);

    // Undo the project removal — snapshot should restore entire subtree
    doUndo();

    // Project restored
    auto projAfter = QCoro::waitFor(m_projCtrl->get({s.projectId}));
    QCOMPARE(projAfter.size(), 1);
    QCOMPARE(projAfter.first().title, u"TestProject"_s);

    // Tasks restored with correct titles
    auto tasksAfter = QCoro::waitFor(m_taskCtrl->get({task1, task2, task3}));
    QCOMPARE(tasksAfter.size(), 3);

    QMap<int, QString> taskTitles;
    for (const auto &t : tasksAfter)
        taskTitles[t.id] = t.title;
    QCOMPARE(taskTitles[task1], u"Implement login"_s);
    QCOMPARE(taskTitles[task2], u"Write tests"_s);
    QCOMPARE(taskTitles[task3], u"Deploy"_s);

    // Comment restored
    auto commentAfter = QCoro::waitFor(m_commentCtrl->get({commentId}));
    QCOMPARE(commentAfter.size(), 1);
    QCOMPARE(commentAfter.first().text, u"Needs more coverage"_s);

    // Project → Tasks relationship restored (ordered)
    auto taskRels = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks));
    QCOMPARE(taskRels.size(), 3);
    QCOMPARE(taskRels, QList<int>({task1, task2, task3}));

    // Project → Tags relationship restored
    auto projTagRels = QCoro::waitFor(
        m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tags));
    QCOMPARE(projTagRels.size(), 2);
    QVERIFY(projTagRels.contains(tagA));
    QVERIFY(projTagRels.contains(tagB));

    // Task1 → Tags relationship restored
    auto task1TagRels = QCoro::waitFor(
        m_taskCtrl->getRelationshipIds(task1, DA::Task::TaskRelationshipField::Tags));
    QCOMPARE(task1TagRels.size(), 1);
    QVERIFY(task1TagRels.contains(tagA));

    // Task2 → Comments relationship restored
    auto task2CommentRels = QCoro::waitFor(
        m_taskCtrl->getRelationshipIds(task2, DA::Task::TaskRelationshipField::Comments));
    QCOMPARE(task2CommentRels.size(), 1);
    QVERIFY(task2CommentRels.contains(commentId));
}

int TestUndoRedo::createCategory(int workspaceId, const QString &name)
{
    DA::Category::CreateCategoryDto dto;
    dto.name = name;
    return QCoro::waitFor(m_categoryCtrl->create({dto}, workspaceId)).first().id;
}

int TestUndoRedo::createTeamMember(int workspaceId, const QString &name)
{
    DA::TeamMember::CreateTeamMemberDto dto;
    dto.name = name;
    dto.email = name + u"@example.org"_s;
    return QCoro::waitFor(m_memberCtrl->create({dto}, workspaceId)).first().id;
}

QList<int> TestUndoRedo::projectTasks(int projectId)
{
    return QCoro::waitFor(m_projCtrl->getRelationshipIds(projectId, DA::Project::ProjectRelationshipField::Tasks));
}

QList<int> TestUndoRedo::taskCategory(int taskId)
{
    return QCoro::waitFor(m_taskCtrl->getRelationshipIds(taskId, DA::Task::TaskRelationshipField::Category));
}

QList<int> TestUndoRedo::projectLead(int projectId)
{
    return QCoro::waitFor(m_projCtrl->getRelationshipIds(projectId, DA::Project::ProjectRelationshipField::Lead));
}

// ---------------------------------------------------------------------------
// A restore never leaves a to-one reference holding two ids
// ---------------------------------------------------------------------------

// A task's category (many-to-one) is cleared when the category is removed.
// Undoing the removal puts it back, as long as the task has no other since.
void TestUndoRedo::testUndoRemoveRestoresManyToOneReference()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int c1 = createCategory(s.workspaceId, u"C1"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {c1}));

    QCoro::waitFor(m_categoryCtrl->remove({c1}));
    QCOMPARE(taskCategory(task), QList<int>());

    doUndo();
    QCOMPARE(taskCategory(task), QList<int>({c1}));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().category, std::optional<int>(c1));
}

// The task was given another category, on another stack, between the removal
// and its undo. The undo added the restored one beside it: the junction of a
// many-to-one field held two rows for the task.
void TestUndoRedo::testUndoRemoveKeepsManyToOneReferenceWrittenSince()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int c1 = createCategory(s.workspaceId, u"C1"_s);
    int c2 = createCategory(s.workspaceId, u"C2"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {c1}));

    QCoro::waitFor(m_categoryCtrl->remove({c1}));
    QCoro::waitFor(m_otherTaskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {c2}));
    doUndo();

    QCOMPARE(QCoro::waitFor(m_categoryCtrl->get({c1})).size(), 1);
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getRelationshipIdsCount(task, DA::Task::TaskRelationshipField::Category)),
             1);
    QCOMPARE(taskCategory(task), QList<int>({c2}));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().category, std::optional<int>(c2));

    // Redo removes the category again and leaves the task's own alone.
    doRedo();
    QCOMPARE(taskCategory(task), QList<int>({c2}));
}

// The same for a weak one-to-one reference (a project's lead).
void TestUndoRedo::testUndoRemoveKeepsOneToOneReferenceWrittenSince()
{
    auto s = createScaffold();
    int m1 = createTeamMember(s.workspaceId, u"m1"_s);
    int m2 = createTeamMember(s.workspaceId, u"m2"_s);
    QCoro::waitFor(m_projCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Lead, {m1}));

    QCoro::waitFor(m_memberCtrl->remove({m1}));
    QCoro::waitFor(
        m_otherProjCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Lead, {m2}));
    doUndo();

    QCOMPARE(QCoro::waitFor(m_projCtrl->getRelationshipIdsCount(s.projectId,
                                                                DA::Project::ProjectRelationshipField::Lead)),
             1);
    QCOMPARE(projectLead(s.projectId), QList<int>({m2}));
}

// The other direction: a removed project comes back with the lead it had,
// unless another project took that member meanwhile. A one-to-one target
// belongs to one source.
void TestUndoRedo::testUndoRemoveDoesNotTakeBackOneToOneTargetHeldSince()
{
    auto s = createScaffold();
    DA::Project::CreateProjectDto projDto;
    projDto.title = u"P2"_s;
    projDto.uuid = QUuid::createUuid();
    projDto.deadline = QDateTime::currentDateTimeUtc();
    int p2 = QCoro::waitFor(m_projCtrl->create({projDto}, s.workspaceId)).first().id;
    int member = createTeamMember(s.workspaceId, u"m"_s);
    QCoro::waitFor(m_projCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Lead, {member}));

    QCoro::waitFor(m_projCtrl->remove({s.projectId}));
    QCoro::waitFor(m_otherProjCtrl->setRelationshipIds(p2, DA::Project::ProjectRelationshipField::Lead, {member}));
    doUndo();

    QCOMPARE(QCoro::waitFor(m_projCtrl->get({s.projectId})).size(), 1);
    QCOMPARE(projectLead(p2), QList<int>({member}));
    QCOMPARE(projectLead(s.projectId), QList<int>());
}

// A strong one-to-one child (a root's workspace) cannot come back while
// another holds its place: the undo fails and changes nothing, and succeeds
// once the place is free.
void TestUndoRedo::testUndoRemoveOfOneToOneChildFailsWhileItsPlaceIsTaken()
{
    auto s = createScaffold();
    auto workspace = [&] {
        return QCoro::waitFor(m_rootCtrl->getRelationshipIds(s.rootId, DA::Root::RootRelationshipField::Workspace));
    };
    int first = s.workspaceId;
    m_manager->clearAllStacks();

    QCoro::waitFor(m_wsCtrl->remove({first}));
    QCOMPARE(workspace(), QList<int>());
    DA::Workspace::WorkspaceController otherWsCtrl(this, 1);
    int second = QCoro::waitFor(otherWsCtrl.create({DA::Workspace::CreateWorkspaceDto{}}, s.rootId)).first().id;

    {
        QVERIFY(m_manager->canUndo(0));
        QSignalSpy spy(m_manager, &FullCppQtApp::Common::UndoRedo::UndoRedoManager::commandFinished);
        m_manager->undo(0);
        QTRY_VERIFY_WITH_TIMEOUT(spy.count() >= 1, 5000);
        QVERIFY(!spy.first().first().toBool());
    }
    QCOMPARE(workspace(), QList<int>({second}));
    QVERIFY2(QCoro::waitFor(m_wsCtrl->get({first})).isEmpty(), "the failed undo left no row behind");
    QVERIFY2(QCoro::waitFor(m_projCtrl->get({s.projectId})).isEmpty(), "nor a row of its subtree");

    QCoro::waitFor(otherWsCtrl.remove({second}));
    doUndo();
    QCOMPARE(workspace(), QList<int>({first}));
    QCOMPARE(QCoro::waitFor(m_projCtrl->get({s.projectId})).size(), 1);
}

// The same for a required one: a project's settings.
void TestUndoRedo::testUndoRemoveOfRequiredOneToOneChildFailsWhileItsPlaceIsTaken()
{
    auto s = createScaffold();
    DA::ProjectSettings::ProjectSettingsController settingsCtrl(this);
    DA::ProjectSettings::ProjectSettingsController otherSettingsCtrl(this, 1);
    auto settings = [&] {
        return QCoro::waitFor(
            m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Settings));
    };
    int first =
        QCoro::waitFor(settingsCtrl.create({DA::ProjectSettings::CreateProjectSettingsDto{}}, s.projectId)).first().id;
    m_manager->clearAllStacks();

    QCoro::waitFor(settingsCtrl.remove({first}));
    QCOMPARE(settings(), QList<int>());
    int second =
        QCoro::waitFor(otherSettingsCtrl.create({DA::ProjectSettings::CreateProjectSettingsDto{}}, s.projectId))
            .first()
            .id;

    {
        QVERIFY(m_manager->canUndo(0));
        QSignalSpy spy(m_manager, &FullCppQtApp::Common::UndoRedo::UndoRedoManager::commandFinished);
        m_manager->undo(0);
        QTRY_VERIFY_WITH_TIMEOUT(spy.count() >= 1, 5000);
        QVERIFY(!spy.first().first().toBool());
    }
    QCOMPARE(settings(), QList<int>({second}));
    QVERIFY2(QCoro::waitFor(settingsCtrl.get({first})).isEmpty(), "the failed undo left no row behind");

    QCoro::waitFor(otherSettingsCtrl.remove({second}));
    doUndo();
    QCOMPARE(settings(), QList<int>({first}));
}

// ---------------------------------------------------------------------------
// A move's undo and redo act on the list as it is
// ---------------------------------------------------------------------------

// Redo moves the items again in the list it finds: a task added on another
// stack between the undo and the redo stays in its project's list.
void TestUndoRedo::testRedoMoveKeepsItemAddedSinceTheUndo()
{
    auto s = createScaffold();
    int a = createTask(s.projectId, u"A"_s);
    int b = createTask(s.projectId, u"B"_s);
    int c = createTask(s.projectId, u"C"_s);

    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {c}, 0));
    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({a, b, c}));
    DA::Task::CreateTaskDto dto;
    dto.title = u"D"_s;
    dto.dueDate = QDateTime::currentDateTimeUtc();
    int d = QCoro::waitFor(m_otherTaskCtrl->create({dto}, s.projectId)).first().id;

    doRedo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({c, a, b, d}));

    // And the undo of that redo puts the moved task back without dropping D.
    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({a, b, c, d}));
}

// The undo wrote back the list the move had found: a task added since left
// its project's list, and stayed in the store.
void TestUndoRedo::testUndoMoveKeepsItemAddedSinceTheMove()
{
    auto s = createScaffold();
    int a = createTask(s.projectId, u"A"_s);
    int b = createTask(s.projectId, u"B"_s);
    int c = createTask(s.projectId, u"C"_s);

    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {c}, 0));
    DA::Task::CreateTaskDto dto;
    dto.title = u"D"_s;
    dto.dueDate = QDateTime::currentDateTimeUtc();
    int d = QCoro::waitFor(m_otherTaskCtrl->create({dto}, s.projectId)).first().id;
    QCOMPARE(projectTasks(s.projectId), QList<int>({c, a, b, d}));

    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({a, b, c, d}));
}

// An item removed on another stack is not brought back by the undo of a
// move, nor by its redo.
void TestUndoRedo::testUndoAndRedoMoveSkipItemRemovedSince()
{
    auto s = createScaffold();
    int a = createTask(s.projectId, u"A"_s);
    int b = createTask(s.projectId, u"B"_s);
    int c = createTask(s.projectId, u"C"_s);

    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {c}, 0));
    QCoro::waitFor(m_otherTaskCtrl->remove({b}));
    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({a, c}));

    QCoro::waitFor(m_otherTaskCtrl->remove({c}));
    doRedo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({a}));
    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({a}));
}

// The undo of a redone move returns to the order the redo found, not to the
// one the first run of the move had found. The redo itself returns the moved
// items to the order the undo found them in, over a reorder made since on
// another stack: undo and redo are each other's inverse.
void TestUndoRedo::testUndoOfRedoneMoveReturnsToTheOrderTheRedoFound()
{
    auto s = createScaffold();
    int a = createTask(s.projectId, u"A"_s);
    int b = createTask(s.projectId, u"B"_s);
    int c = createTask(s.projectId, u"C"_s);

    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {c}, 0));
    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({a, b, c}));

    QCoro::waitFor(
        m_otherProjCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {b, a, c}));
    doRedo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({c, a, b}));
    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({b, a, c}));
}

// ---------------------------------------------------------------------------
// Removing a target tells the rows that pointed at it
// ---------------------------------------------------------------------------

// Removing a category clears the category of the tasks that had it. Neither
// the removal nor its undo or redo said anything about those tasks, and a
// task read before the removal was still served with the removed category.
void TestUndoRedo::testRemovingTargetAnnouncesReferrers()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    using CommonField = FullCppQtApp::Common::DirectAccess::Task::TaskRelationshipField;
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int category = createCategory(s.workspaceId, u"C"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {category}));
    // Read it once, as a view showing the task would have.
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().category, std::optional<int>(category));

    auto taskEvents = m_eventRegistry->taskEvents();
    QSignalSpy changed(taskEvents.data(), &TaskEvents::relationshipChanged);
    QSignalSpy updated(taskEvents.data(), &TaskEvents::updated);
    auto expectAnnounced = [&](const QList<int> &expected) {
        QTRY_COMPARE(changed.count(), 1);
        QCOMPARE(changed.first().at(0).toInt(), task);
        QCOMPARE(changed.first().at(1).value<CommonField>(), CommonField::Category);
        QCOMPARE(changed.first().at(2).value<QList<int>>(), expected);
        QTRY_COMPARE(updated.count(), 1);
        QCOMPARE(updated.first().first().value<QList<int>>(), QList<int>({task}));
        changed.clear();
        updated.clear();
    };

    QCoro::waitFor(m_categoryCtrl->remove({category}));
    expectAnnounced({});
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().category, std::optional<int>());

    doUndo();
    expectAnnounced({category});
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().category, std::optional<int>(category));

    doRedo();
    expectAnnounced({});
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().category, std::optional<int>());
}

// The same for a list: every task that held the removed tag is announced,
// with what it has left, in one `updated`; a task that did not hold it is not.
void TestUndoRedo::testRemovingTargetAnnouncesListReferrers()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int t1 = createTask(s.projectId, u"T1"_s);
    int t2 = createTask(s.projectId, u"T2"_s);
    int untouched = createTask(s.projectId, u"T3"_s);
    int gone = createTag(s.workspaceId, u"gone"_s, u"#000"_s);
    int kept = createTag(s.workspaceId, u"kept"_s, u"#fff"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(t1, DA::Task::TaskRelationshipField::Tags, {gone, kept}));
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(t2, DA::Task::TaskRelationshipField::Tags, {gone}));
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(untouched, DA::Task::TaskRelationshipField::Tags, {kept}));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({t1})).first().tags.size(), 2);

    auto taskEvents = m_eventRegistry->taskEvents();
    QSignalSpy changed(taskEvents.data(), &TaskEvents::relationshipChanged);
    QSignalSpy updated(taskEvents.data(), &TaskEvents::updated);

    QCoro::waitFor(m_tagCtrl->remove({gone}));

    QTRY_COMPARE(changed.count(), 2);
    QHash<int, QList<int>> announced;
    for (const auto &call : changed)
        announced.insert(call.at(0).toInt(), call.at(2).value<QList<int>>());
    QCOMPARE(announced.value(t1), QList<int>({kept}));
    QVERIFY(announced.contains(t2));
    QCOMPARE(announced.value(t2), QList<int>());
    QTRY_COMPARE(updated.count(), 1);
    auto ids = updated.first().first().value<QList<int>>();
    std::sort(ids.begin(), ids.end());
    QCOMPARE(ids, QList<int>({t1, t2}));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({t1})).first().tags, QList<int>({kept}));
}

int TestUndoRedo::createProject(int workspaceId, const QString &title)
{
    DA::Project::CreateProjectDto dto;
    dto.title = title;
    dto.uuid = QUuid::createUuid();
    dto.deadline = QDateTime::currentDateTimeUtc();
    return QCoro::waitFor(m_projCtrl->create({dto}, workspaceId)).first().id;
}

void TestUndoRedo::undoExpectingFailure()
{
    QVERIFY(m_manager->canUndo(0));
    QSignalSpy spy(m_manager, &FullCppQtApp::Common::UndoRedo::UndoRedoManager::commandFinished);
    m_manager->undo(0);
    QTRY_VERIFY_WITH_TIMEOUT(spy.count() >= 1, 5000);
    QVERIFY(!spy.first().first().toBool());
}

void TestUndoRedo::redoExpectingFailure()
{
    QVERIFY(m_manager->canRedo(0));
    QSignalSpy spy(m_manager, &FullCppQtApp::Common::UndoRedo::UndoRedoManager::commandFinished);
    m_manager->redo(0);
    QTRY_VERIFY_WITH_TIMEOUT(spy.count() >= 1, 5000);
    QVERIFY(!spy.first().first().toBool());
}

// Removing a member tells the project it led (a weak one-to-one field).
void TestUndoRedo::testRemovingTargetAnnouncesOneToOneReferrer()
{
    using ProjectEvents = FullCppQtApp::Common::DirectAccess::Project::ProjectEvents;
    using CommonField = FullCppQtApp::Common::DirectAccess::Project::ProjectRelationshipField;
    auto s = createScaffold();
    int member = createTeamMember(s.workspaceId, u"m"_s);
    QCoro::waitFor(m_projCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Lead, {member}));
    QCOMPARE(QCoro::waitFor(m_projCtrl->get({s.projectId})).first().lead, std::optional<int>(member));

    auto projectEvents = m_eventRegistry->projectEvents();
    QSignalSpy changed(projectEvents.data(), &ProjectEvents::relationshipChanged);
    auto expectLead = [&](const QList<int> &expected) {
        QTRY_COMPARE(changed.count(), 1);
        QCOMPARE(changed.first().at(0).toInt(), s.projectId);
        QCOMPARE(changed.first().at(1).value<CommonField>(), CommonField::Lead);
        QCOMPARE(changed.first().at(2).value<QList<int>>(), expected);
        changed.clear();
    };

    QCoro::waitFor(m_memberCtrl->remove({member}));
    expectLead({});
    QCOMPARE(QCoro::waitFor(m_projCtrl->get({s.projectId})).first().lead, std::optional<int>());
    doUndo();
    expectLead({member});
    QCOMPARE(QCoro::waitFor(m_projCtrl->get({s.projectId})).first().lead, std::optional<int>(member));
}

// Removing a tag tells the system that pinned it (a weak one-to-many list).
void TestUndoRedo::testRemovingTargetAnnouncesOneToManyReferrer()
{
    using SystemEvents = FullCppQtApp::Common::DirectAccess::System::SystemEvents;
    using CommonField = FullCppQtApp::Common::DirectAccess::System::SystemRelationshipField;
    auto s = createScaffold();
    DA::System::SystemController systemCtrl(this);
    int system = QCoro::waitFor(systemCtrl.create({DA::System::CreateSystemDto{}}, s.rootId)).first().id;
    int pinned = createTag(s.workspaceId, u"pinned"_s, u"#111111"_s);
    int other = createTag(s.workspaceId, u"other"_s, u"#222222"_s);
    QCoro::waitFor(
        systemCtrl.setRelationshipIds(system, DA::System::SystemRelationshipField::PinnedTags, {pinned, other}));
    // Read it once, as a view showing the system would have (the list has no order of its own).
    QCOMPARE(QCoro::waitFor(systemCtrl.get({system})).first().pinnedTags.size(), 2);

    auto systemEvents = m_eventRegistry->systemEvents();
    QSignalSpy changed(systemEvents.data(), &SystemEvents::relationshipChanged);
    QCoro::waitFor(m_tagCtrl->remove({pinned}));

    QTRY_COMPARE(changed.count(), 1);
    QCOMPARE(changed.first().at(0).toInt(), system);
    QCOMPARE(changed.first().at(1).value<CommonField>(), CommonField::PinnedTags);
    QCOMPARE(changed.first().at(2).value<QList<int>>(), QList<int>({other}));
    QCOMPARE(QCoro::waitFor(systemCtrl.get({system})).first().pinnedTags, QList<int>({other}));
}

// ---------------------------------------------------------------------------
// A restore writes only what an ordinary write could
// ---------------------------------------------------------------------------

// A project is removed, then the rows its fields and its task's fields pointed
// at. Undoing the project's removal brings it back without them.
void TestUndoRedo::testUndoRemoveDropsTargetsRemovedSince()
{
    auto s = createScaffold();
    int project = createProject(s.workspaceId, u"P2"_s);
    int member = createTeamMember(s.workspaceId, u"m"_s);
    int goneTag = createTag(s.workspaceId, u"gone"_s, u"#111111"_s);
    int keptTag = createTag(s.workspaceId, u"kept"_s, u"#222222"_s);
    int category = createCategory(s.workspaceId, u"C"_s);
    int task = createTask(project, u"K"_s);
    QCoro::waitFor(m_projCtrl->setRelationshipIds(project, DA::Project::ProjectRelationshipField::Lead, {member}));
    QCoro::waitFor(
        m_projCtrl->setRelationshipIds(project, DA::Project::ProjectRelationshipField::Tags, {goneTag, keptTag}));
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {category}));
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {keptTag, goneTag}));
    m_manager->clearAllStacks();

    QCoro::waitFor(m_projCtrl->remove({project}));
    DA::TeamMember::TeamMemberController otherMemberCtrl(this, 1);
    DA::Tag::TagController otherTagCtrl(this, 1);
    DA::Category::CategoryController otherCategoryCtrl(this, 1);
    QCoro::waitFor(otherMemberCtrl.remove({member}));
    QCoro::waitFor(otherTagCtrl.remove({goneTag}));
    QCoro::waitFor(otherCategoryCtrl.remove({category}));
    doUndo();

    const auto restored = QCoro::waitFor(m_projCtrl->get({project}));
    QCOMPARE(restored.size(), 1);
    QCOMPARE(restored.first().lead, std::optional<int>());
    QCOMPARE(restored.first().tags, QList<int>({keptTag}));
    QCOMPARE(projectTasks(project), QList<int>({task}));
    const auto restoredTask = QCoro::waitFor(m_taskCtrl->get({task}));
    QCOMPARE(restoredTask.size(), 1);
    QCOMPARE(restoredTask.first().category, std::optional<int>());
    QCOMPARE(restoredTask.first().tags, QList<int>({keptTag}));
}

// A category is removed, then the task that had it. Undoing the category's
// removal says nothing about the task and writes no row for it.
void TestUndoRedo::testUndoRemoveLeavesReferrerRemovedSinceAlone()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int task = createTask(s.projectId, u"K"_s);
    int category = createCategory(s.workspaceId, u"C"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {category}));
    m_manager->clearAllStacks();

    QCoro::waitFor(m_categoryCtrl->remove({category}));
    QCoro::waitFor(m_otherTaskCtrl->remove({task}));
    QTest::qWait(50);
    auto taskEvents = m_eventRegistry->taskEvents();
    QSignalSpy changed(taskEvents.data(), &TaskEvents::relationshipChanged);
    QSignalSpy updated(taskEvents.data(), &TaskEvents::updated);
    doUndo();
    QTest::qWait(50);

    QCOMPARE(changed.count(), 0);
    QCOMPARE(updated.count(), 0);
    QCOMPARE(taskCategory(task), QList<int>());
    QCOMPARE(QCoro::waitFor(m_categoryCtrl->get({category})).size(), 1);
}

// The same for an exclusive field: a member led a project, the member is
// removed, then the project. The restored member is free to lead another.
void TestUndoRedo::testUndoRemoveLeavesExclusiveReferrerRemovedSinceAlone()
{
    using ProjectEvents = FullCppQtApp::Common::DirectAccess::Project::ProjectEvents;
    auto s = createScaffold();
    int project = createProject(s.workspaceId, u"P2"_s);
    int member = createTeamMember(s.workspaceId, u"m"_s);
    QCoro::waitFor(m_projCtrl->setRelationshipIds(project, DA::Project::ProjectRelationshipField::Lead, {member}));
    m_manager->clearAllStacks();

    QCoro::waitFor(m_memberCtrl->remove({member}));
    QCoro::waitFor(m_otherProjCtrl->remove({project}));
    QTest::qWait(50);
    auto projectEvents = m_eventRegistry->projectEvents();
    QSignalSpy changed(projectEvents.data(), &ProjectEvents::relationshipChanged);
    doUndo();
    QTest::qWait(50);

    QCOMPARE(changed.count(), 0);
    QCOMPARE(projectLead(project), QList<int>());
    QCoro::waitFor(
        m_otherProjCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Lead, {member}));
    QCOMPARE(projectLead(s.projectId), QList<int>({member}));
}

// A task is removed, then its project. The task cannot come back under a
// project that does not exist: the undo fails and changes nothing.
void TestUndoRedo::testUndoRemoveFailsWhileTheOwnerIsGone()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int project = createProject(s.workspaceId, u"P2"_s);
    int task = createTask(project, u"K"_s);
    m_manager->clearAllStacks();

    QCoro::waitFor(m_taskCtrl->remove({task}));
    QCoro::waitFor(m_otherProjCtrl->remove({project}));
    QTest::qWait(50);
    auto taskEvents = m_eventRegistry->taskEvents();
    QSignalSpy created(taskEvents.data(), &TaskEvents::created);
    undoExpectingFailure();
    QTest::qWait(50);

    QCOMPARE(created.count(), 0);
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({task})).isEmpty());
    QCOMPARE(projectTasks(project), QList<int>());
    QVERIFY(m_manager->canUndo(0));
    QVERIFY(!m_manager->canRedo(0));
}

// A task whose category was removed is given another on another stack. The
// undo of the removal leaves the task with the newer one, and so has nothing
// to say about the task.
void TestUndoRedo::testUndoRemoveAnnouncesOnlyTheReferrersItChanged()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int kept = createTask(s.projectId, u"kept"_s);
    int moved = createTask(s.projectId, u"moved"_s);
    int c1 = createCategory(s.workspaceId, u"C1"_s);
    int c2 = createCategory(s.workspaceId, u"C2"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(kept, DA::Task::TaskRelationshipField::Category, {c1}));
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(moved, DA::Task::TaskRelationshipField::Category, {c1}));
    m_manager->clearAllStacks();

    QCoro::waitFor(m_categoryCtrl->remove({c1}));
    QCoro::waitFor(m_otherTaskCtrl->setRelationshipIds(moved, DA::Task::TaskRelationshipField::Category, {c2}));
    QTest::qWait(50);
    auto taskEvents = m_eventRegistry->taskEvents();
    QSignalSpy changed(taskEvents.data(), &TaskEvents::relationshipChanged);
    QSignalSpy updated(taskEvents.data(), &TaskEvents::updated);
    doUndo();

    QTRY_COMPARE(changed.count(), 1);
    QTest::qWait(50);
    QCOMPARE(changed.count(), 1);
    QCOMPARE(changed.first().at(0).toInt(), kept);
    QCOMPARE(updated.count(), 1);
    QCOMPARE(updated.first().first().value<QList<int>>(), QList<int>({kept}));
    QCOMPARE(taskCategory(moved), QList<int>({c2}));
    QCOMPARE(taskCategory(kept), QList<int>({c1}));
}

// A task removed from an ordered list comes back to the place it had among
// the tasks that are still there.
void TestUndoRedo::testUndoRemovePutsChildBackWhereItWas()
{
    auto s = createScaffold();
    int a = createTask(s.projectId, u"A"_s);
    int b = createTask(s.projectId, u"B"_s);
    int c = createTask(s.projectId, u"C"_s);
    m_manager->clearAllStacks();

    QCoro::waitFor(m_taskCtrl->remove({b}));
    int d = QCoro::waitFor(m_otherTaskCtrl->create({[] {
                                                       DA::Task::CreateTaskDto dto;
                                                       dto.title = u"D"_s;
                                                       dto.dueDate = QDateTime::currentDateTimeUtc();
                                                       return dto;
                                                   }()},
                                                   s.projectId))
                .first()
                .id;
    doUndo();

    QCOMPARE(projectTasks(s.projectId), QList<int>({a, b, c, d}));
}

// A move that leaves the list as it was says nothing about the project, when
// it is run and when it is redone over a list already in the moved order.
void TestUndoRedo::testMoveThatChangesNothingAnnouncesNothing()
{
    using ProjectEvents = FullCppQtApp::Common::DirectAccess::Project::ProjectEvents;
    auto s = createScaffold();
    int a = createTask(s.projectId, u"A"_s);
    int b = createTask(s.projectId, u"B"_s);
    m_manager->clearAllStacks();
    QTest::qWait(50);
    auto projectEvents = m_eventRegistry->projectEvents();
    QSignalSpy changed(projectEvents.data(), &ProjectEvents::relationshipChanged);
    QSignalSpy updated(projectEvents.data(), &ProjectEvents::updated);
    const auto before = QCoro::waitFor(m_projCtrl->get({s.projectId})).first().updatedAt;

    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {}, 0));
    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {a}, 0));
    QTest::qWait(50);
    QCOMPARE(changed.count(), 0);
    QCOMPARE(updated.count(), 0);
    QCOMPARE(QCoro::waitFor(m_projCtrl->get({s.projectId})).first().updatedAt, before);

    m_manager->clearAllStacks();
    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {b}, 0));
    QTRY_COMPARE(changed.count(), 1);
    doUndo();
    QCoro::waitFor(
        m_otherProjCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {b, a}));
    QTest::qWait(50);
    changed.clear();
    doRedo();
    QTest::qWait(50);
    QCOMPARE(changed.count(), 0);
    QCOMPARE(projectTasks(s.projectId), QList<int>({b, a}));
}

// ---------------------------------------------------------------------------
// The undo of an update and of a relationship write
// ---------------------------------------------------------------------------

// A task is renamed, then removed off the stack. The undo of the rename has
// no row to write: the task stays removed and nothing is announced.
void TestUndoRedo::testUndoUpdateDoesNotBringBackRowRemovedSince()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int task = createTask(s.projectId, u"Old"_s);
    m_manager->clearAllStacks();

    DA::Task::UpdateTaskDto renamed(QCoro::waitFor(m_taskCtrl->get({task})).first());
    renamed.title = u"New"_s;
    QCoro::waitFor(m_taskCtrl->update({renamed}));
    QCoro::waitFor(m_otherTaskCtrl->remove({task}));
    QTest::qWait(50);

    auto taskEvents = m_eventRegistry->taskEvents();
    QSignalSpy updated(taskEvents.data(), &TaskEvents::updated);
    QSignalSpy created(taskEvents.data(), &TaskEvents::created);
    doUndo();
    QTest::qWait(50);
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({task})).isEmpty());
    QCOMPARE(projectTasks(s.projectId), QList<int>());
    doRedo();
    QTest::qWait(50);
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({task})).isEmpty());
    QCOMPARE(updated.count(), 0);
    QCOMPARE(created.count(), 0);
}

// A task's tags are cleared, then one of the tags is removed off the stack.
// The undo of the clearing cannot write the old list, which names a tag that
// does not exist: it fails and changes nothing, each time it is asked.
void TestUndoRedo::testUndoRelationshipWriteNamesNoTargetRemovedSince()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"K"_s);
    int gone = createTag(s.workspaceId, u"gone"_s, u"#111111"_s);
    int kept = createTag(s.workspaceId, u"kept"_s, u"#222222"_s);
    auto tags = [&] {
        return QCoro::waitFor(m_taskCtrl->getRelationshipIds(task, DA::Task::TaskRelationshipField::Tags));
    };
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {gone, kept}));
    m_manager->clearAllStacks();
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {}));
    DA::Tag::TagController otherTagCtrl(nullptr, 1);
    QCoro::waitFor(otherTagCtrl.remove({gone}));
    QTest::qWait(50);

    for (int attempt = 0; attempt < 2; ++attempt)
    {
        undoExpectingFailure();
        QCOMPARE(tags(), QList<int>());
        QVERIFY(m_manager->canUndo(0));
        QVERIFY(!m_manager->canRedo(0));
    }
}

// A task's tags are cleared, then the task is removed off the stack. The undo
// of the clearing has no row to give the tags back to: it fails, and no row of
// the junction table is written under the id of a task that does not exist.
void TestUndoRedo::testUndoRelationshipWriteOfRowRemovedSinceWritesNothing()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"K"_s);
    int tag = createTag(s.workspaceId, u"t"_s, u"#111111"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {tag}));
    m_manager->clearAllStacks();
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {}));
    QCoro::waitFor(m_otherTaskCtrl->remove({task}));
    QTest::qWait(50);

    undoExpectingFailure();
    QVERIFY(QCoro::waitFor(m_taskCtrl->get({task})).isEmpty());
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getRelationshipIds(task, DA::Task::TaskRelationshipField::Tags)), QList<int>());
    QVERIFY(m_manager->canUndo(0));
}

// ---------------------------------------------------------------------------
// The scenarios shared with the Rust functional suite
// ---------------------------------------------------------------------------

void TestUndoRedo::testSharedOrderedListScenarios_data()
{
    QTest::addColumn<QJsonObject>("scenario");
    QFile file(QStringLiteral(QLEANY_SHARED_TESTS_DIR "/ordered_list_scenarios.json"));
    QVERIFY2(file.open(QIODevice::ReadOnly), qPrintable(file.fileName()));
    const auto scenarios = QJsonDocument::fromJson(file.readAll()).object().value("scenarios"_L1).toArray();
    QVERIFY(!scenarios.isEmpty());
    for (const auto &value : scenarios)
    {
        const auto scenario = value.toObject();
        QTest::newRow(qPrintable(scenario.value("name"_L1).toString())) << scenario;
    }
}

void TestUndoRedo::testSharedOrderedListScenarios()
{
    QFETCH(QJsonObject, scenario);
    auto s = createScaffold();
    QHash<QString, int> ids;
    for (const auto &name : scenario.value("initial"_L1).toArray())
        ids.insert(name.toString(), createTask(s.projectId, name.toString()));
    m_manager->clearAllStacks();

    auto idsOf = [&ids](const QJsonValue &names) {
        QList<int> list;
        for (const auto &name : names.toArray())
        {
            if (!ids.contains(name.toString()))
                qFatal("no task named %s", qPrintable(name.toString()));
            list.append(ids.value(name.toString()));
        }
        return list;
    };
    auto namesOf = [&ids](const QList<int> &list) {
        QStringList names;
        for (int id : list)
        {
            const auto name = ids.key(id);
            names.append(name.isEmpty() ? u"?%1"_s.arg(id) : name);
        }
        return names;
    };
    using Field = DA::Project::ProjectRelationshipField;

    const auto steps = scenario.value("steps"_L1).toArray();
    for (qsizetype index = 0; index < steps.size(); ++index)
    {
        const auto step = steps.at(index).toObject();
        const auto op = step.value("op"_L1).toString();
        const QByteArray where = "step " + QByteArray::number(index) + " (" + op.toUtf8() + ")";
        if (op == "remove"_L1)
            QCoro::waitFor(m_taskCtrl->remove(idsOf(step.value("items"_L1))));
        else if (op == "move"_L1)
            QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, Field::Tasks, idsOf(step.value("items"_L1)),
                                                           step.value("to"_L1).toInt()));
        // As in Rust, an undo or redo with nothing to undo or redo does nothing: a move that
        // changed nothing leaves no entry
        else if (op == "undo"_L1)
        {
            if (m_manager->canUndo(0))
                doUndo();
        }
        else if (op == "redo"_L1)
        {
            if (m_manager->canRedo(0))
                doRedo();
        }
        else if (op == "other_add"_L1)
        {
            DA::Task::CreateTaskDto dto;
            dto.title = step.value("item"_L1).toString();
            dto.dueDate = QDateTime::currentDateTimeUtc();
            const auto created =
                QCoro::waitFor(m_otherTaskCtrl->create({dto}, s.projectId, step.value("at"_L1).toInt()));
            QVERIFY2(created.size() == 1, where.constData());
            ids.insert(dto.title, created.first().id);
        }
        else if (op == "other_remove"_L1)
            QCoro::waitFor(m_otherTaskCtrl->remove(idsOf(step.value("items"_L1))));
        else if (op == "other_move"_L1)
            QCoro::waitFor(m_otherProjCtrl->moveRelationshipIds(s.projectId, Field::Tasks,
                                                                idsOf(step.value("items"_L1)),
                                                                step.value("to"_L1).toInt()));
        else if (op == "other_set"_L1)
            QCoro::waitFor(m_otherProjCtrl->setRelationshipIds(s.projectId, Field::Tasks, idsOf(step.value("list"_L1))));
        else if (op == "expect"_L1)
        {
            QStringList expected;
            for (const auto &name : step.value("list"_L1).toArray())
                expected.append(name.toString());
            const auto found = namesOf(projectTasks(s.projectId));
            QVERIFY2(found == expected, (where + ": expected " + expected.join(u',').toUtf8() + ", found " +
                                         found.join(u',').toUtf8())
                                            .constData());
        }
        else
            QFAIL(qPrintable(u"unknown op "_s + op));
        if (QTest::currentTestFailed())
            QFAIL(where.constData());
    }
}

// The invariant: on the list as it is, an undo followed at once by a redo of the same entry gives
// back the list they started from, and so does a redo followed at once by an undo; neither drops
// an id nor writes one twice. In between, another stack adds, removes and moves items at random.
// The Rust suite checks the same
// (test_move_undo_and_redo_are_inverses_whatever_another_stack_does).
void TestUndoRedo::testMoveUndoRedoAreInverses()
{
    using Field = DA::Project::ProjectRelationshipField;
    for (quint32 seed = 1; seed <= 25; ++seed)
    {
        QRandomGenerator rng(seed);
        auto s = createScaffold();
        QList<int> alive;
        const int initial = 3 + rng.bounded(4);
        for (int i = 0; i < initial; ++i)
            alive.append(createTask(s.projectId, u"t%1"_s.arg(i)));
        m_manager->clearAllStacks();

        // Between one and three distinct items of `list`, in a random order
        auto someOf = [&rng](QList<int> pool) {
            QList<int> picked;
            const int count = 1 + std::min<int>(rng.bounded(3), pool.size() - 1);
            for (int i = 0; i < count; ++i)
                picked.append(pool.takeAt(rng.bounded(int(pool.size()))));
            return picked;
        };

        for (int step = 0; step < 15; ++step)
        {
            const auto list = projectTasks(s.projectId);
            const QByteArray context = "seed " + QByteArray::number(seed) + ", step " + QByteArray::number(step);
            switch (rng.bounded(7))
            {
            case 0:
            case 1:
                if (!list.isEmpty())
                    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, Field::Tasks, someOf(list),
                                                                   rng.bounded(int(list.size()) + 1)));
                break;
            case 2:
                if (m_manager->canUndo(0))
                    doUndo();
                break;
            case 3:
                if (m_manager->canRedo(0))
                    doRedo();
                break;
            case 4: {
                DA::Task::CreateTaskDto dto;
                dto.title = u"added"_s;
                dto.dueDate = QDateTime::currentDateTimeUtc();
                alive.append(QCoro::waitFor(m_otherTaskCtrl->create({dto}, s.projectId,
                                                                    rng.bounded(int(list.size()) + 1)))
                                 .first()
                                 .id);
                break;
            }
            case 5:
                if (!list.isEmpty())
                {
                    const int gone = list.at(rng.bounded(int(list.size())));
                    QCoro::waitFor(m_otherTaskCtrl->remove({gone}));
                    alive.removeAll(gone);
                }
                break;
            default:
                if (!list.isEmpty())
                    QCoro::waitFor(m_otherProjCtrl->moveRelationshipIds(s.projectId, Field::Tasks, someOf(list),
                                                                        rng.bounded(int(list.size()) + 1)));
                break;
            }
            if (QTest::currentTestFailed())
                QFAIL(context.constData());

            const auto start = projectTasks(s.projectId);
            auto sorted = start;
            std::sort(sorted.begin(), sorted.end());
            auto expected = alive;
            std::sort(expected.begin(), expected.end());
            QVERIFY2(sorted == expected, (context + ": the list holds each task once").constData());

            if (m_manager->canUndo(0))
            {
                doUndo();
                doRedo();
                QVERIFY2(projectTasks(s.projectId) == start, (context + ": undo then redo").constData());
            }
            if (m_manager->canRedo(0))
            {
                doRedo();
                doUndo();
                QVERIFY2(projectTasks(s.projectId) == start, (context + ": redo then undo").constData());
            }
            if (QTest::currentTestFailed())
                QFAIL(context.constData());
        }
    }
}

// ---------------------------------------------------------------------------
// Every write names only rows that exist
// ---------------------------------------------------------------------------
// The Rust suite checks the same in test_relationship_targets.rs.

static constexpr int Missing = 999999;

// updateWithRelationships checked no target at all: a to-one field took an id that names no row,
// and the junction tables have no foreign key to refuse it.
void TestUndoRedo::testUpdateWithRelationshipsRefusesMissingToOneTarget()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    m_manager->clearAllStacks();
    auto dto = QCoro::waitFor(m_taskCtrl->get({task})).first();
    dto.category = Missing;
    dto.title = u"renamed"_s;

    QVERIFY(QCoro::waitFor(m_taskCtrl->updateWithRelationships({dto})).isEmpty());
    const auto after = QCoro::waitFor(m_taskCtrl->get({task})).first();
    QCOMPARE(after.category, std::optional<int>());
    QCOMPARE(after.title, u"T"_s);
    QVERIFY(!m_manager->canUndo(0));
}

// The same for a list field.
void TestUndoRedo::testUpdateWithRelationshipsRefusesMissingListTarget()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int tag = createTag(s.workspaceId, u"kept"_s, u"#ffffff"_s);
    auto dto = QCoro::waitFor(m_taskCtrl->get({task})).first();
    dto.tags = {tag, Missing};

    QVERIFY(QCoro::waitFor(m_taskCtrl->updateWithRelationships({dto})).isEmpty());
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().tags, QList<int>());
}

// create checked no target either.
void TestUndoRedo::testCreateRefusesMissingTarget()
{
    auto s = createScaffold();
    const auto before = projectTasks(s.projectId);
    DA::Task::CreateTaskDto withCategory;
    withCategory.title = u"T"_s;
    withCategory.dueDate = QDateTime::currentDateTimeUtc();
    withCategory.category = Missing;
    QVERIFY(QCoro::waitFor(m_taskCtrl->create({withCategory}, s.projectId)).isEmpty());

    DA::Task::CreateTaskDto withTags;
    withTags.title = u"T"_s;
    withTags.dueDate = QDateTime::currentDateTimeUtc();
    withTags.tags = {Missing};
    QVERIFY(QCoro::waitFor(m_taskCtrl->create({withTags}, s.projectId)).isEmpty());

    QCOMPARE(projectTasks(s.projectId), before);
}

// A required to-one field holds 0 until it is given a row: 0 names no row and is not a target to
// check. A project is created before its settings.
void TestUndoRedo::testCreateAcceptsRequiredToOneFieldNotGivenYet()
{
    auto s = createScaffold();
    QVERIFY(createProject(s.workspaceId, u"P2"_s) > 0);
}

// A task's category is changed from c1 to c2, then c1 is removed on another stack. The undo would
// give the task back a category that does not exist: it fails and changes nothing, each time.
void TestUndoRedo::testUndoUpdateWithRelationshipsFailsWhileOldTargetIsGone()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int c1 = createCategory(s.workspaceId, u"c1"_s);
    int c2 = createCategory(s.workspaceId, u"c2"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {c1}));
    m_manager->clearAllStacks();

    auto dto = QCoro::waitFor(m_taskCtrl->get({task})).first();
    dto.category = c2;
    QCOMPARE(QCoro::waitFor(m_taskCtrl->updateWithRelationships({dto})).size(), 1);
    DA::Category::CategoryController otherCategoryCtrl(this, 1);
    QCoro::waitFor(otherCategoryCtrl.remove({c1}));
    QTest::qWait(50);

    for (int attempt = 0; attempt < 2; ++attempt)
    {
        undoExpectingFailure();
        QCOMPARE(taskCategory(task), QList<int>({c2}));
        QVERIFY(m_manager->canUndo(0));
        QVERIFY(!m_manager->canRedo(0));
    }
}

// The redo has the same duty: a task is given category c1, the update is undone, the category is
// removed on another stack, then the update redone.
void TestUndoRedo::testRedoUpdateWithRelationshipsFailsWhileTargetIsGone()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int c1 = createCategory(s.workspaceId, u"c1"_s);
    m_manager->clearAllStacks();

    auto dto = QCoro::waitFor(m_taskCtrl->get({task})).first();
    dto.category = c1;
    QCOMPARE(QCoro::waitFor(m_taskCtrl->updateWithRelationships({dto})).size(), 1);
    doUndo();
    QCOMPARE(taskCategory(task), QList<int>());
    DA::Category::CategoryController otherCategoryCtrl(this, 1);
    QCoro::waitFor(otherCategoryCtrl.remove({c1}));
    QTest::qWait(50);

    for (int attempt = 0; attempt < 2; ++attempt)
    {
        redoExpectingFailure();
        QCOMPARE(taskCategory(task), QList<int>());
        QVERIFY(m_manager->canRedo(0));
        QVERIFY(!m_manager->canUndo(0));
    }
}

// ---------------------------------------------------------------------------
// A move of ids the list does not hold
// ---------------------------------------------------------------------------

// A move of an id the list does not hold, or of one id twice, is refused and writes nothing, as
// in Rust (moves_require_ordered_relationships_and_distinct_existing_members). It used to skip
// such ids and move the others.
void TestUndoRedo::testMoveRequiresDistinctMembersOfTheList()
{
    using ProjectEvents = FullCppQtApp::Common::DirectAccess::Project::ProjectEvents;
    auto s = createScaffold();
    int first = createTask(s.projectId, u"First"_s);
    int second = createTask(s.projectId, u"Second"_s);
    int other = createProject(s.workspaceId, u"Other"_s);
    int foreign = createTask(other, u"Foreign"_s);
    m_manager->clearAllStacks();
    QTest::qWait(50);
    auto projectEvents = m_eventRegistry->projectEvents();
    QSignalSpy changed(projectEvents.data(), &ProjectEvents::relationshipChanged);

    for (const QList<int> &ids : {QList<int>{Missing}, QList<int>{foreign}, QList<int>{second, second},
                                  QList<int>{Missing, second}})
    {
        QVERIFY(QCoro::waitFor(
                    m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, ids, 0))
                    .isEmpty());
        QCOMPARE(projectTasks(s.projectId), QList<int>({first, second}));
        QVERIFY(!m_manager->canUndo(0));
    }
    QTest::qWait(50);
    QCOMPARE(changed.count(), 0);

    QCOMPARE(QCoro::waitFor(
                 m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {second}, 0)),
             QList<int>({second, first}));
}

// ---------------------------------------------------------------------------
// A statement that fails during a restore fails the command
// ---------------------------------------------------------------------------

void TestUndoRedo::renameTable(const QString &from, const QString &to)
{
    const auto name = u"tst_undo_redo_sabotage"_s;
    {
        QSqlDatabase db = QSqlDatabase::addDatabase(u"QSQLITE"_s, name);
        db.setDatabaseName(m_dbContext->getDatabaseName());
        QVERIFY(db.open());
        QSqlQuery q(db);
        QVERIFY2(q.exec(u"ALTER TABLE %1 RENAME TO %2"_s.arg(from, to)), qPrintable(q.lastError().text()));
        db.close();
    }
    QSqlDatabase::removeDatabase(name);
}

// A task with a tag is removed, then the undo cannot write the junction row of its tag. The
// failed INSERT was logged and the command committed: the task came back without its tag, and
// was announced as created. The undo now fails and changes nothing, and works once the table is
// back.
void TestUndoRedo::testUndoRemoveFailsWhenAJunctionRowCannotBeWritten()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int tag = createTag(s.workspaceId, u"t"_s, u"#111111"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {tag}));
    m_manager->clearAllStacks();
    QCoro::waitFor(m_taskCtrl->remove({task}));
    QTest::qWait(50);

    renameTable(u"task_tags_to_tag_junction"_s, u"task_tags_off"_s);
    if (QTest::currentTestFailed())
        return;
    auto taskEvents = m_eventRegistry->taskEvents();
    QSignalSpy created(taskEvents.data(), &TaskEvents::created);
    undoExpectingFailure();
    QTest::qWait(50);
    renameTable(u"task_tags_off"_s, u"task_tags_to_tag_junction"_s);

    QCOMPARE(created.count(), 0);
    QVERIFY2(QCoro::waitFor(m_taskCtrl->get({task})).isEmpty(), "the failed undo left no row behind");
    QCOMPARE(projectTasks(s.projectId), QList<int>());
    QVERIFY(m_manager->canUndo(0));

    doUndo();
    QCOMPARE(projectTasks(s.projectId), QList<int>({task}));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().tags, QList<int>({tag}));
}

// The settings of a project are removed, then the undo cannot read whether their place is taken.
// The failed probe read as "the place is free" and the restore went on, its writes failing in
// turn: the settings came back unlinked. The undo now fails and changes nothing.
void TestUndoRedo::testUndoRemoveFailsWhenThePlaceCannotBeRead()
{
    auto s = createScaffold();
    DA::ProjectSettings::ProjectSettingsController settingsCtrl(this);
    int settings =
        QCoro::waitFor(settingsCtrl.create({DA::ProjectSettings::CreateProjectSettingsDto{}}, s.projectId)).first().id;
    m_manager->clearAllStacks();
    QCoro::waitFor(settingsCtrl.remove({settings}));
    QTest::qWait(50);

    renameTable(u"project_settings_to_project_settings_junction"_s, u"project_settings_off"_s);
    if (QTest::currentTestFailed())
        return;
    undoExpectingFailure();
    QTest::qWait(50);
    renameTable(u"project_settings_off"_s, u"project_settings_to_project_settings_junction"_s);

    QVERIFY2(QCoro::waitFor(settingsCtrl.get({settings})).isEmpty(), "the failed undo left no row behind");
    QVERIFY(m_manager->canUndo(0));
    doUndo();
    QCOMPARE(QCoro::waitFor(m_projCtrl->getRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Settings)),
             QList<int>({settings}));
}

// The same for an ordinary write of an ordered list: its statements failed, were logged, and the
// command reported success and took its place on the undo stack. It now fails and is dropped.
void TestUndoRedo::testOrderedListWriteFailsWhenItsTableCannotBeWritten()
{
    auto s = createScaffold();
    int a = createTask(s.projectId, u"A"_s);
    int b = createTask(s.projectId, u"B"_s);
    m_manager->clearAllStacks();
    QSignalSpy errors(m_eventRegistry, &FullCppQtApp::Common::DirectAccess::EventRegistry::errorOccurred);

    renameTable(u"project_tasks_to_task_junction"_s, u"project_tasks_off"_s);
    if (QTest::currentTestFailed())
        return;
    QCoro::waitFor(m_projCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {b, a}));
    QTest::qWait(50);
    renameTable(u"project_tasks_off"_s, u"project_tasks_to_task_junction"_s);

    QVERIFY(errors.count() >= 1);
    QVERIFY(!m_manager->canUndo(0));
    QCOMPARE(projectTasks(s.projectId), QList<int>({a, b}));
}

// An entity table's statements: a failed INSERT was logged and the loop went on, and the command
// reported success with a row that was never written.
void TestUndoRedo::testCreateFailsWhenItsTableCannotBeWritten()
{
    createScaffold();
    m_manager->clearAllStacks();
    const auto before = QCoro::waitFor(m_taskCtrl->getAll()).size();
    QSignalSpy errors(m_eventRegistry, &FullCppQtApp::Common::DirectAccess::EventRegistry::errorOccurred);

    renameTable(u"task"_s, u"task_off"_s);
    if (QTest::currentTestFailed())
        return;
    DA::Task::CreateTaskDto dto;
    dto.title = u"T"_s;
    dto.dueDate = QDateTime::currentDateTimeUtc();
    const auto created = QCoro::waitFor(m_taskCtrl->createOrphans({dto}));
    QTest::qWait(50);
    renameTable(u"task_off"_s, u"task"_s);

    QVERIFY(created.isEmpty());
    QVERIFY(errors.count() >= 1);
    QVERIFY(!m_manager->canUndo(0));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getAll()).size(), before);
}

// A failed read of the rows to update was taken for "no such row": the update wrote nothing and
// reported success.
void TestUndoRedo::testUpdateFailsWhenItsTableCannotBeRead()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"Old"_s);
    m_manager->clearAllStacks();
    DA::Task::UpdateTaskDto renamed(QCoro::waitFor(m_taskCtrl->get({task})).first());
    renamed.title = u"New"_s;
    QSignalSpy errors(m_eventRegistry, &FullCppQtApp::Common::DirectAccess::EventRegistry::errorOccurred);

    renameTable(u"task"_s, u"task_off"_s);
    if (QTest::currentTestFailed())
        return;
    const auto updated = QCoro::waitFor(m_taskCtrl->update({renamed}));
    QTest::qWait(50);
    renameTable(u"task_off"_s, u"task"_s);

    QVERIFY(updated.isEmpty());
    QVERIFY(errors.count() >= 1);
    QVERIFY(!m_manager->canUndo(0));
}

// The junction tables of the other relationship kinds: their statements failed, were logged, and
// the command reported success and took its place on the undo stack, announcing a change it had
// not written. Each now fails the command, writes nothing and announces nothing.
template <typename Write>
void TestUndoRedo::expectWriteFailsWithout(const QString &table, QSignalSpy &events, Write write)
{
    m_manager->clearAllStacks();
    QTest::qWait(50);
    events.clear();
    QSignalSpy errors(m_eventRegistry, &FullCppQtApp::Common::DirectAccess::EventRegistry::errorOccurred);
    renameTable(table, table + u"_off"_s);
    if (QTest::currentTestFailed())
        return;
    write();
    QTest::qWait(50);
    renameTable(table + u"_off"_s, table);
    QVERIFY(errors.count() >= 1);
    QVERIFY(!m_manager->canUndo(0));
    QCOMPARE(events.count(), 0);
}

void TestUndoRedo::testOneToOneWriteFailsWhenItsTableCannotBeWritten()
{
    using ProjectEvents = FullCppQtApp::Common::DirectAccess::Project::ProjectEvents;
    auto s = createScaffold();
    int lead = createTeamMember(s.workspaceId, u"m"_s);
    QSignalSpy changed(m_eventRegistry->projectEvents().data(), &ProjectEvents::relationshipChanged);
    expectWriteFailsWithout(u"project_lead_to_team_member_junction"_s, changed, [&] {
        QCoro::waitFor(m_projCtrl->setRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Lead, {lead}));
    });
    QCOMPARE(projectLead(s.projectId), QList<int>());
}

void TestUndoRedo::testManyToOneWriteFailsWhenItsTableCannotBeWritten()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int category = createCategory(s.workspaceId, u"C"_s);
    QSignalSpy changed(m_eventRegistry->taskEvents().data(), &TaskEvents::relationshipChanged);
    expectWriteFailsWithout(u"task_category_to_category_junction"_s, changed, [&] {
        QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Category, {category}));
    });
    QCOMPARE(taskCategory(task), QList<int>());
}

void TestUndoRedo::testOneToManyWriteFailsWhenItsTableCannotBeWritten()
{
    using WorkspaceEvents = FullCppQtApp::Common::DirectAccess::Workspace::WorkspaceEvents;
    auto s = createScaffold();
    int c1 = createCategory(s.workspaceId, u"c1"_s);
    int c2 = createCategory(s.workspaceId, u"c2"_s);
    DA::Workspace::WorkspaceController wsCtrl(this);
    auto categories = [&] {
        auto ids = QCoro::waitFor(wsCtrl.getRelationshipIds(s.workspaceId, DA::Workspace::WorkspaceRelationshipField::Categories));
        std::sort(ids.begin(), ids.end());
        return ids;
    };
    QSignalSpy changed(m_eventRegistry->workspaceEvents().data(), &WorkspaceEvents::relationshipChanged);
    expectWriteFailsWithout(u"workspace_categories_to_category_junction"_s, changed, [&] {
        QCoro::waitFor(wsCtrl.setRelationshipIds(s.workspaceId, DA::Workspace::WorkspaceRelationshipField::Categories, {c2}));
    });
    QCOMPARE(categories(), QList<int>({c1, c2}));
}

void TestUndoRedo::testManyToManyWriteFailsWhenItsTableCannotBeWritten()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int tag = createTag(s.workspaceId, u"t"_s, u"#111111"_s);
    QSignalSpy changed(m_eventRegistry->taskEvents().data(), &TaskEvents::relationshipChanged);
    expectWriteFailsWithout(u"task_tags_to_tag_junction"_s, changed, [&] {
        QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {tag}));
    });
    QCOMPARE(QCoro::waitFor(m_taskCtrl->get({task})).first().tags, QList<int>());
}

// A savepoint statement that fails, inside a command, throws: the command fails and its
// transaction is rolled back. It was logged, and the work the savepoint was meant to take back
// stayed and was committed. Here the savepoint is gone because the transaction under it was
// committed behind its back.
void TestUndoRedo::testSavepointStatementThatFailsThrows()
{
    FullCppQtApp::Common::Database::DbSubContext sub(*m_dbContext);
    QVERIFY(sub.beginTransaction());
    sub.createSavepoint();
    QSqlDatabase db = sub.getConnection();
    QVERIFY(db.commit());
    QVERIFY_THROWS_EXCEPTION(std::runtime_error, sub.rollbackToSavepoint());
    QVERIFY_THROWS_EXCEPTION(std::runtime_error, sub.releaseSavepoint());
    sub.rollback();
}

// A task's tags are set to the tags it has, then another stack adds a tag. The undo of the first
// write gave the task its old list back, dropping the tag added since. A write of the list a row
// holds changes nothing to undo: its command is dropped from the stack once it has run, as Rust
// never pushes it. The Rust suite checks the same in test_no_op_writes.rs.
void TestUndoRedo::testRelationshipWriteThatChangedNothingHasNothingToUndo()
{
    using TaskEvents = FullCppQtApp::Common::DirectAccess::Task::TaskEvents;
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int a = createTag(s.workspaceId, u"a"_s, u"#111111"_s);
    int b = createTag(s.workspaceId, u"b"_s, u"#222222"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a}));
    m_manager->clearAllStacks();
    QSignalSpy changed(m_eventRegistry->taskEvents().data(), &TaskEvents::relationshipChanged);

    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a}));
    QTest::qWait(50);
    // Nothing changed: no entry is left, as in Rust
    QVERIFY(!m_manager->canUndo(0));

    DA::Task::TaskController otherTaskCtrl(this, 1);
    QCoro::waitFor(otherTaskCtrl.setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a, b}));
    QTest::qWait(50);
    changed.clear();
    QVERIFY(!m_manager->canUndo(0));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getRelationshipIds(task, DA::Task::TaskRelationshipField::Tags)), QList<int>({a, b}));
    QCOMPARE(changed.count(), 0);
}

// A self-referential list may name a row created in the same batch, by the id it is given. The
// check left out every id of the batch, and a new row's id is 0: a list holding 0 was not checked,
// and a junction row to no row was written. The Rust suite checks the same
// (test_create_refuses_zero_in_a_self_referential_list).
void TestUndoRedo::testCreateRefusesZeroInSelfReferentialList()
{
    auto s = createScaffold();
    int first = createTask(s.projectId, u"First"_s);
    const auto before = projectTasks(s.projectId);
    DA::Task::CreateTaskDto zero;
    zero.title = u"T"_s;
    zero.dueDate = QDateTime::currentDateTimeUtc();
    zero.blockedBy = {0};
    QVERIFY(QCoro::waitFor(m_taskCtrl->create({zero}, s.projectId)).isEmpty());
    QCOMPARE(projectTasks(s.projectId), before);

    DA::Task::CreateTaskDto real = zero;
    real.blockedBy = {first};
    const auto created = QCoro::waitFor(m_taskCtrl->create({real}, s.projectId));
    QCOMPARE(created.size(), 1);
    QCOMPARE(created.first().blockedBy, QList<int>({first}));
}

// Asked for what they cannot do, the savepoint helpers logged and returned, and the command went
// on as if its savepoint were there. They throw now.
void TestUndoRedo::testSavepointHelpersRefuseWhatTheyCannotDo()
{
    FullCppQtApp::Common::Database::DbSubContext sub(*m_dbContext);
    QVERIFY(sub.beginTransaction());
    QVERIFY_THROWS_EXCEPTION(std::logic_error, sub.rollbackToSavepoint());
    QVERIFY_THROWS_EXCEPTION(std::logic_error, sub.releaseSavepoint());
    sub.createSavepoint();
    QVERIFY_THROWS_EXCEPTION(std::logic_error, sub.createSavepoint());
    sub.releaseSavepoint();
    sub.createSavepoint(); // released: another may open
    sub.rollbackToSavepoint();
    sub.releaseSavepoint();
    QVERIFY(sub.commit());
}

// `m_weight != weight` held that a NaN differs from itself and that -0.0 equals 0.0: setting the
// same NaN again announced a change and dirtied the model, and a sign flip of a zero was dropped.
void TestUndoRedo::testSingleEntityTellsSignedZerosApartAndNaNsNot()
{
    DA::Task::SingleTask single;
    single.setWeight(0.0f);
    QSignalSpy changed(&single, &DA::Task::SingleTask::weightChanged);
    single.setWeight(0.0f);
    QCOMPARE(changed.count(), 0);
    single.setWeight(-0.0f);
    QCOMPARE(changed.count(), 1);
    QVERIFY(std::signbit(single.weight()));
    single.setWeight(std::numeric_limits<float>::quiet_NaN());
    QCOMPARE(changed.count(), 2);
    single.setWeight(std::numeric_limits<float>::quiet_NaN());
    QCOMPARE(changed.count(), 2);
}

// A list model's setData of a QList<float> compares through the QList<float> / QList<QVariant>
// operator: a NaN set again is no change (no write), a sign flip of a zero is one. The calls are
// made back to back, before the backend's answer replaces the row: what is compared is the row as
// setData left it. (The SQLite store keeps neither the sign of a zero nor a NaN in a list; that is
// the store's, not this comparison's.)
void TestUndoRedo::testListModelSetDataOfFloatListTellsSignedZerosApartAndNaNsNot()
{
    using Model = DA::Workspace::WorkspaceProjectsListModel;
    auto s = createScaffold();
    Model model;
    model.setWorkspaceId(s.workspaceId);
    QTRY_VERIFY(model.rowCount() >= 1);
    int row = -1;
    for (int i = 0; i < model.rowCount(); ++i)
    {
        if (model.data(model.index(i), Model::IdRole).toInt() == s.projectId)
            row = i;
    }
    QVERIFY(row >= 0);
    const auto index = model.index(row);
    const float nan = std::numeric_limits<float>::quiet_NaN();

    QVERIFY(model.setData(index, QVariantList{QVariant(0.0f)}, Model::ScoresRole));
    QVERIFY(model.setData(index, QVariantList{QVariant(-0.0f)}, Model::ScoresRole));
    QVERIFY(!model.setData(index, QVariantList{QVariant(-0.0f)}, Model::ScoresRole));
    QVERIFY(model.setData(index, QVariantList{QVariant(nan)}, Model::ScoresRole));
    QVERIFY(!model.setData(index, QVariantList{QVariant(nan)}, Model::ScoresRole));
    QTest::qWait(200); // let the backend updates finish before the model goes
}

// A relationship write that changed nothing, made after an undo, discarded the redo branch: its
// command was pushed (which clears the redo stack) before it ran. Rust never pushes such a command.
// It is now dropped from the stack once it has run and changed nothing, and the redo branch it had
// set aside comes back. The Rust suite checks the same
// (test_a_write_that_changed_nothing_keeps_the_redo_branch).
void TestUndoRedo::testWriteThatChangedNothingKeepsTheRedoBranch()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int a = createTag(s.workspaceId, u"a"_s, u"#111111"_s);
    int b = createTag(s.workspaceId, u"b"_s, u"#222222"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a}));
    m_manager->clearAllStacks();
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a, b}));
    doUndo();
    QVERIFY(m_manager->canRedo(0));

    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a}));
    QCoro::waitFor(m_projCtrl->moveRelationshipIds(s.projectId, DA::Project::ProjectRelationshipField::Tasks, {task}, 0));
    QTest::qWait(50);
    QVERIFY(m_manager->canRedo(0));
    QVERIFY(!m_manager->canUndo(0));
    doRedo();
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getRelationshipIds(task, DA::Task::TaskRelationshipField::Tags)), QList<int>({a, b}));
}

// Two relationship writes on one stack through the real controllers, the second started before the
// first has finished (QCoro tasks start at once). Both write the list held: the redo branch stays.
// The second push used to overwrite the redo branch the first had set aside.
void TestUndoRedo::testConcurrentWritesThatChangedNothingKeepTheRedoBranch()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int a = createTag(s.workspaceId, u"a"_s, u"#111111"_s);
    int b = createTag(s.workspaceId, u"b"_s, u"#222222"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a}));
    m_manager->clearAllStacks();
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a, b}));
    doUndo();

    auto first = m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a});
    auto second = m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a});
    QCoro::waitFor(first);
    QCoro::waitFor(second);
    QTest::qWait(50);
    QVERIFY(m_manager->canRedo(0));
    QVERIFY(!m_manager->canUndo(0));
    doRedo();
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getRelationshipIds(task, DA::Task::TaskRelationshipField::Tags)), QList<int>({a, b}));
}

// The same, the second write a change: it is the one entry recorded, it ends the redo branch, and
// its undo gives back the list it found.
void TestUndoRedo::testConcurrentWriteThatChangesIsRecordedAlone()
{
    auto s = createScaffold();
    int task = createTask(s.projectId, u"T"_s);
    int a = createTag(s.workspaceId, u"a"_s, u"#111111"_s);
    int b = createTag(s.workspaceId, u"b"_s, u"#222222"_s);
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a}));
    m_manager->clearAllStacks();
    QCoro::waitFor(m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a, b}));
    doUndo();

    auto first = m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {a});
    auto second = m_taskCtrl->setRelationshipIds(task, DA::Task::TaskRelationshipField::Tags, {b});
    QCoro::waitFor(first);
    QCoro::waitFor(second);
    QTest::qWait(50);
    QCOMPARE(m_manager->undoCount(0), 1);
    QVERIFY(!m_manager->canRedo(0));
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getRelationshipIds(task, DA::Task::TaskRelationshipField::Tags)), QList<int>({b}));
    doUndo();
    QCOMPARE(QCoro::waitFor(m_taskCtrl->getRelationshipIds(task, DA::Task::TaskRelationshipField::Tags)), QList<int>({a}));
}

QTEST_MAIN(TestUndoRedo)
#include "tst_undo_redo.moc"
