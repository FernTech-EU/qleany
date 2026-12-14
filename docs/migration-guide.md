# Migration Guide

This document covers breaking changes between manifest schema versions and how to upgrade.

---

## v2.1.0 to next

**Qleany version**: unreleased

The manifest schema goes to **v7**, for the new `transient` entity option. The
change is additive, so an existing manifest needs no edit: `qleany` migrates a
v6 manifest in memory on load, whether or not it already uses the key, and
writes the new version the next time it saves.

A manifest saved at v7 is rejected by Qleany 2.1.0 and older with *"Manifest
schema version 7 is newer than supported version 6"*. Keep a v6 copy if an
older generator still has to read it.

### Fixed: undoing a removal could leave a to-one reference with two targets

Rust and C++/Qt. Undoing the removal of an entity puts it back in the
relationships that pointed at it. For a `many_to_one` or `one_to_one` field the
restore added the entity back without looking at what the field held: when the
referrer had been given another target between the removal and its undo (on
another undo stack, or with `UNTRACKED_STACK_ID`), the junction held two targets
for a field that has one. In Rust the entity then read the older one; in C++/Qt
`getRelationshipIdsCount` answered 2.

A restore now gives a to-one field its target back only while the field holds
none. The same holds the other way round: an entity that comes back with a
`one_to_one`, `one_to_many` or `ordered_one_to_many` field does not take a
target that another entity holds now.

One case cannot keep both: a **strong** `one_to_one` child whose place was
given to another child since. Keeping the newer child would leave the restored
one without an owner. That undo now fails and changes nothing (Rust:
`RepositoryError::ConstraintViolation`, the entry stays on the undo stack;
C++/Qt: the command reports failure and its transaction is rolled back). It
works once the place is free.

Regenerate `common/src/database/hashmap_store.rs` and
`common/src/direct_access/*/*_repository.rs` (Rust), or
`common/database/snapshot_types.h` and `common/direct_access/*/*_table.cpp`
(C++/Qt). `hashmap_store::reconcile_backref_list` is `pub(crate)` and takes a
fourth argument; nothing outside the generated repositories calls it.

### Fixed: removing an entity said nothing about the entities that pointed at it

Rust and C++/Qt. Removing an entity takes it out of every relationship that
pointed at it. Only the owner's list was announced. A task whose category was
removed changed, and no event said so, on the removal or on its redo; in Rust
the undo did announce the task.

- Rust: `remove` and `remove_multi` now send, for each relationship that held a
  removed entity, one `Updated` of the referring entity: the referring rows in
  `ids`, and what each has left in `data`
  ([the form below](#changed-a-multi-row-update-sends-one-event-per-changed-relationship)).
  Regenerate `common/src/direct_access/*/*_repository.rs`,
  `common/src/database/hashmap_store.rs` and `common/src/event.rs`.
- C++/Qt: the referring entity's events emit `relationshipChanged` for each such
  row and one `updated` for all, on the removal, its undo and its redo. The
  table cache also kept serving those rows as they were before the removal or
  the undo, for as long as its entries lived: a task read once still showed the
  removed category, and after the undo did not show it again. Both are dropped
  now. Regenerate `common/direct_access/*/*_repository.{h,cpp}` and
  `*_table.{h,cpp}`. `I<Entity>Table` gains two pure virtual methods,
  `invalidateCache` and `getReferrerIds`: a hand-written table has to implement
  them.

A listener that refreshes on these events runs once more per removal. One that
took every `Updated` of an entity for a change the user made to it now also
gets the ones a removal elsewhere causes; in Rust `data` tells them apart.

### Fixed: a group kept the name of a level cancelled around the one that gave it

Rust. `begin_composite`, `begin_composite`, `begin_composite_labeled(x)`, a
command, `end_composite`, `cancel_composite`, a command, `end_composite`
recorded an entry named `x` that held only the last command. The cancel takes
back everything the naming level added, and now its name too: a name belongs to
the level that gave it, then, once that level has ended, to the level around
it, and goes when the level it belongs to is cancelled. A name whose level
ended inside a level that is not cancelled stays, as before. Regenerate
`common/src/undo_redo.rs`. The C++/Qt undo system has no nested groups.

### Fixed: the undo and the redo of a move wrote a whole list back

Rust and C++/Qt. `move_relationship` records a reorder, but its undo wrote back
the list the move had found, and in Rust its redo wrote back the list the undo
had found (since 2.0.2; before that it redid the move). An item added to the list between
the two, on another stack or untracked, was dropped from the list and stayed in
the store without an owner; one removed in between made the undo fail in Rust
(`child entities do not exist`), and in C++/Qt came back as a dangling id.

Both now reorder the list as they find it. The undo puts the items the move
found back in the order they had; the redo moves the same items again. An item
added since keeps its place and one removed since stays out. In C++/Qt
`OrderedOneToMany::moveRightIds` also ignores an id the list does not hold.
Regenerate `common/src/direct_access/use_cases/move_relationship.rs` (Rust), or
`common/direct_access/use_case_helpers/move_relationship_ids_uc.h` and
`common/database/junction_table_ops/ordered_one_to_many.cpp` (C++/Qt).

### Changed: a multi-row update sends one event per changed relationship

Rust. Since `update_with_relationships_multi` names the relationships it
changed (see [transient](#new-entity-option-transient-for-rows-the-application-does-not-save)),
it sent one event per row and per field: giving one tag to four rows was four
events, where 2.1.0 sent one. It now sends one event per relationship field,
for all the rows of which that field changed: the rows in `ids`, and in `data`
one list per row in the same order, separated by semicolons.
`"Tags:4,7;;4"` gives the first row tags 4 and 7, the second none, the third
tag 4. With one row it is `"Tags:4,7"`, the form `set_relationship` sends, so
`update_with_relationships` and the relationship setters are unchanged. The
text before the first colon is the field in every case, which is all
`is_mutation_event` and the mobile bridge's listener read.
`common::event::relationship_update_data(field, rows)` builds the text. The
events a removal sends for the rows that pointed at a removed entity have the
same form.

A listener that reads the ids out of `data` has to split on `;` before `,`
when `ids` holds more than one row. C++/Qt always sent one `updated` for the
whole call and still does.

### Fixed: trailing whitespace left in generated Rust

A template's conditional lines render as indentation with nothing after it.
rustfmt removes those, except inside an expression it cannot format, which in
the mobile bridge is every call whose path is wider than the line limit
(`update_<entity>_with_relationships_multi` for a non-undoable entity with a
long name). Generation printed `left behind trailing whitespace`, and
`cargo fmt` refused the file afterwards. Rendered `.rs` files no longer end a
line with a space or a tab. Regenerate the affected file; no other file changes.

### Fixed: a DTO enum carrying another enum of its feature

A complex variant may name another enum (`Found(Vec<MentionHit>)`). When that
enum was declared by the same feature's DTOs, two files were wrong:

- The feature's `dtos.rs` imported it from `common::entities`, a few lines above
  its own definition of the same name (rustc E0255). Only names the feature does
  not declare are imported now. A variant using `EntityId` also gets the
  `use common::types::EntityId;` it lacked.
- The mobile bridge's `<feature>_commands.rs` defines the mirror as
  `Mobile<Feature><Enum>` but named it `Mobile<Enum>` inside the variant, a type
  that does not exist, or the mirror of an entity enum of the same name. It now
  uses the feature-prefixed name.

When a feature and an entity both declare an enum of one name, a variant of that
feature's DTOs means the feature's. Regenerate `<feature>/src/dtos.rs` and
`mobile_bridge/src/<feature>_commands.rs` for the features concerned, and remove
any hand correction of the `use common::entities::{...}` line. Features without
such a variant regenerate unchanged.

### Check: an enum variant naming an enum it cannot reach (C45)

Rule **C45** accepted any enum name the manifest declared anywhere, and looked
DTO enums up in the order the DTOs appear. Two consequences, both fixed:

- A DTO enum variant naming an enum that only **another feature's** DTOs declare
  passed the check, and the generated code did not compile: the feature's
  `dtos.rs` imported the name from `common::entities`, and the mobile bridge
  named a `Mobile<Enum>` that does not exist. It is now a critical error that
  names both features. Declare the enum in a DTO of the referencing feature too,
  or make it an entity enum.
- A variant naming an enum that a **later** DTO of its own feature declares was
  refused as an unknown type. It is accepted now.

An entity enum variant naming a DTO enum was already refused; the message now
says why (`common` does not depend on the feature crates) instead of "unknown
type". A manifest that generated compiling code is not affected.

### New warning: W08, a variant naming an enum declared on both sides

A name declared both as an entity enum and as an enum of a feature's DTOs
stands, in a variant of that feature's DTOs, for the feature's enum: the nearer
of the two, generated in the module the variant itself is generated in. An
entity enum variant cannot name a DTO enum (C45), so there it is the entity
enum. This was how the generators behaved; it is now stated in the
[manifest reference](manifest-reference.md#complex-enum-variants-rust-only).

With the same values on both sides nobody can tell the two apart and the check
says nothing. With other values the check warns:

> **W08**: A DTO enum variant references a name declared both as an entity enum
> and, with other values, as an enum of its feature's DTOs: the feature's enum
> is the one used

Nothing changes in the generated code. If the entity's enum was meant, rename
the feature's.

### New check: C51, two mobile bridge types with one name

The bridge names what it mirrors by gluing names together: an entity enum `E`
is `MobileE`, an entity `E` is `MobileEDto`, `MobileCreateEDto`,
`MobileERelationshipField` and `MobileERelationshipDto`, and a DTO or DTO enum
`X` of feature `f` is `MobileFX`. Two different declarations can give one name:

| Declarations | Both generated as |
|--------------|-------------------|
| entity enum `InvoiceStatus`; enum `Status` of feature `invoice`'s DTOs | `MobileInvoiceStatus` |
| enum `Kind` of feature `task_management`; enum `ManagementKind` of feature `task` | `MobileTaskManagementKind` |
| entity `Task`; entity enum `TaskDto` | `MobileTaskDto` |
| entity enum `EventKind`; the bridge's own `MobileEventKind` | `MobileEventKind` |

Such a manifest passed the check and the bridge then failed to build, on
*"symbol `UNIFFI_META_MOBILE_BRIDGE_ENUM_MOBILEINVOICESTATUS` is already
defined"* inside generated code: UniFFI exports one symbol per type name for the
whole crate, whatever module the type is in. It is now a critical error, only
when `rust_ios` or `rust_android` is enabled:

> **C51**: With rust_ios or rust_android: two types of the mobile bridge must
> not get the same name

The message names the declarations and the name they share. Names are compared
without their case, as that symbol is. Rename one of the declarations. The
names the bridge generates are unchanged, so a manifest whose bridge builds
today is not affected.

### Changed: `MobileError::OperationFailed` carries `reason`, not `message`

UniFFI turns each variant of an error into a Kotlin class that extends
`kotlin.Exception`, with one `val` per field and an `override val message` it
writes itself. A field named `message` was therefore declared twice in
`MobileException.OperationFailed`, and the Kotlin bindings of every generated
bridge failed to compile. The field is now `reason`, next to `detail`, the
whole account of the failure with its causes (see the next section).

Regenerate `mobile_bridge/src/errors.rs` and the bindings. Code that reads the
field changes:

| | Before | After |
|---|---|---|
| Rust | `MobileError::OperationFailed { message }` | `MobileError::OperationFailed { reason, detail }` |
| Swift | `catch MobileError.OperationFailed(let message)` | `catch MobileError.OperationFailed(let reason, let detail)` |
| Kotlin | did not compile | `e.reason`, `e.detail` on `MobileException.OperationFailed` |

### Changed: the result of a long operation says how it ended

A long operation stores a result only when it succeeds. The generated
`get_<use_case>_result` read that store and nothing else, so it returned
`Ok(None)` for an operation that had failed or been cancelled, exactly as for
one still running. A caller polling it waited forever; the documented way out
was a second call to `get_operation_status()`, which the mobile bridge did not
expose at all.

`Ok(None)` now means "still running" and nothing else:

| Operation | `get_<use_case>_result` before | now |
|-----------|-------------------------------|-----|
| running | `Ok(None)` | `Ok(None)` |
| completed | `Ok(Some(dto))` | `Ok(Some(dto))` |
| failed | `Ok(None)` | `Err`, downcasts to `OperationError::Failed { reason, detail }` |
| cancelled | `Ok(None)` | `Err`, downcasts to `OperationError::Cancelled` |
| unknown id | `Ok(None)` | `Err`, downcasts to `OperationError::NotFound(id)` |

`Ok(Some(dto))` means "completed" and nothing else. A result that
`store_operation_result()` is given while the operation still runs (a partial
result) used to be returned by the typed getter as if it were the operation's
result: while it ran, after it had failed or been cancelled, and for good. It
is not returned by the typed getters any more, at any time. It is still stored,
it is kept when the operation fails or is cancelled, and
`get_operation_result()`, the untyped getter, returns it; that getter says
nothing about how the operation ended. Code that showed a partial result by
polling the typed getter reads `get_operation_result()` instead and
deserializes the string itself. `store_operation_result()` returns an error for
an operation that has completed, whose result it would replace.

An answer other than "still running" is final, until the operation is
forgotten. The manager now keeps how an operation ended apart from its handle:
`cleanup_finished_operations()` drops the handles (the operation is no longer
listed and its progress is gone) and `get_operation_status()`,
`get_operation_outcome()` and the typed getters go on answering. They used to
forget a failed or cancelled operation there, and report one that had stored a
partial result as completed.

That record is bounded, as the C++/Qt one is: the manager remembers the 64
most recently finished operations (`DEFAULT_FINISHED_RETENTION`). When one
more finishes, the status, result and failure detail of the oldest are
forgotten together, and `get_operation_outcome()` and the typed getters answer
the new `OperationError::Forgotten(id)` for it (`get_operation_status()`
answers `None`, as for an unknown id). A running operation is never forgotten
and does not count, and the operation that has just finished is always kept,
so the handler of its final event reads it. `OperationError::NotFound` is an id
that was never issued, in the exact form issued (`op_<n>`). Choose the bound
with `LongOperationManager::with_finished_retention(n)` or
`set_finished_retention(n)` (for instance
`lock_or_recover(&ctx.long_operation_manager).set_finished_retention(16)` at
start-up), not by editing the generated file; 0 is taken as 1, and lowering it
forgets the oldest at once. `store_operation_result()` refuses an id the
manager does not record (never issued, or forgotten): what it stored would
never be dropped. The completion signal stays unbounded in what it answers:
`wait_for()` on a forgotten id returns at once. It answers only for ids in
the form issued: `op_0` or `op_01` was never issued and never reads finished
(the watermark used to answer `true` for them).

The bound is a contract with the application: it must exceed the number of
operations that can end before a listener handles an end. An operation is
never forgotten by the end that records it, and its final event is sent
before the next end can be recorded; but the event hub queues events, so a
listener that handles the `Completed` of an operation after more than the
retention of other ends reads `Forgotten`, and the result is gone (the
`Completed` payload is only `{"id"}`; a `Failed` one carries `error` and
`detail`). A listener that needs the result takes it when it handles the
event; a caller that polls polls within that window. At retention 1, two
operations ending before anything reads them leave the first `Forgotten`.

An id is recorded as running before the `Started` event is sent and before
the counter shows it issued, so a listener that polls on `Started` reads
"running": it could read `Forgotten`, briefly, in earlier builds of this
version.

A cancel is a request, and only the operation's end settles it:

- `cancel_operation()` sets the operation's cancel flag and does nothing else.
  It sends no event, the status stays `Running`, the typed getters and
  `get_operation_outcome()` go on answering "still running", and
  `is_operation_finished()` stays `false`, so `cleanup_finished_operations()`
  keeps the operation. It still returns `true`, which says the id is known.
- What the operation returns decides how it ended. A result is `Completed`,
  with that result stored: the request came too late to stop it, and what it
  did is done. An error is `Cancelled` when a cancel was asked for, unless the
  operation marked it with the new `common::long_operation::past_no_return()`
  as an error of work done past the point from which a cancel no longer stops
  it: that one is `Failed`, with the error's own text. Marking changes nothing
  of the error's text or causes (`is_past_no_return()` tells it, anywhere in
  the chain of causes: under `.context(..)`, which 2.1.0's check already saw
  through, and now also under an error that returns the marked one from
  `source()`; anyhow's own conversion to `Box<dyn Error>` hides it). A panic is
  `Failed`, cancel or not.
- If the operation had already ended, `cancel_operation()` changes nothing.
- An operation whose result cannot be serialized has failed: its status is
  `Failed` with the serializer's message and it sends `Failed`. It used to be
  `Completed`, send `Completed`, and have no result to give.
- A panic in the worker outside the use case's own code (while the result is
  serialized, say) is a failure too. It used to kill the worker thread and
  leave the operation `Running`, and its waiters asleep, for good.

This replaces the rule of earlier builds of this version, where
`cancel_operation()` made a running operation `Cancelled` at once and its
result was dropped: a caller polling then read "cancelled, no result" of an
operation that went on and completed. An operation that checks its cancel flag
and returns an error is unaffected. One that returns a value after noticing the
flag (a partial answer, an empty list) is now `Completed` with that value:
return an error there if the caller must see `Cancelled`.

A failure's reason, the `String` of `OperationStatus::Failed` and the `reason`
of `OperationError::Failed` and of the bridge's `OperationFailed`, is the
error's own text (`{e}`): the outermost context, which is where callers read a
tag from. The whole account, causes included (`{e:#}`), is the failure's
detail: the `detail` of `OperationError::Failed` and of the bridge's
`OperationFailed`, so a caller that polls has it too. It is kept with the
status, and so for as long as the status is; it is logged once with
`log::error!` and travels in the `LongOperationEvent::Failed` payload as
`detail`, next to `error`: `{"id", "error", "detail"}`.
`OperationStatus::Failed` keeps its one `String`, the reason.

Each operation sends one final event (`Completed`, `Failed` or `Cancelled`),
and no `Progress` after it:

- A cancelled operation used to send `Cancelled` twice, once from
  `cancel_operation()` and once from the worker when it noticed, with the
  progress it reported in between. It is sent once now, by the worker when
  the operation has stopped; progress it reports on its way out comes before.
- Progress an operation reports after it has been settled is still stored, and
  `get_operation_progress()` returns it; no event is sent for it.
- `OperationCompletion`, which answers `wait_for()` and `is_finished()`, no
  longer keeps one id per operation ever run: ids finished in sequence collapse
  into a watermark, and only those that finished while an earlier one still ran
  are held one by one.
- The final event is sent after the status and the result are written, so a
  listener that asks for the result on receiving it gets it. It used to be sent
  just before, and could be answered "still running".

`common::long_operation` gains the `OperationError` enum and
`LongOperationManager::get_operation_outcome()`, which the typed getters call;
`frontend::commands::long_operation_commands` gains `get_operation_outcome()`.
The signatures of the typed getters are unchanged, and so is
`get_operation_result()`.

In the mobile bridge, `<feature>_get_<use_case>_result` fails with
`MobileError::OperationFailed { reason, detail }`, the new
`MobileError::OperationCancelled` or, for an id that is not tracked, the new
`MobileError::OperationNotFound { operation_id }`; Kotlin throws
`MobileException.OperationFailed` / `.OperationCancelled` / `.OperationNotFound`
from the `...ResultAsync` wrappers, Swift throws the matching `MobileError`
cases. `reason` is the operation's own message, `detail` adds its causes.
For any other method, `OperationFailed` wraps an `anyhow::Error` as before:
`reason` is its whole account, and `detail` the same.

The bridge asks the frontend getter, then reads the operation's status from the
long operation manager and lets the status decide; the getter's answer is used
only for an operation that completed. So it does not depend on what the getter
reports: a bridge regenerated with `common/src/long_operation.rs` (whose
`get_operation_outcome()` it reads a failure's detail from) over feature and
frontend crates from Qleany 2.1.0 or older gives the same five answers, and
does not return the partial result those getters hand over for an operation
that still runs, failed or was cancelled. When the getter said "not yet" and the status then says "completed", the getter
is asked once more, so one call never answers "still running" for an operation
that had ended when it returned.

The bridge reads the operation's state in one call, `get_operation_outcome()`,
because the manager forgets a status and its result together and two reads
could fall on either side of that. An operation the manager has forgotten is
`OperationNotFound`, as one it never issued: a caller polling long after the
end, with as many as the retention finished since, gets that instead of the
answer it would have had. The bridge itself never calls the cleanup.

A long operation with no output DTO made the bridge fail to compile, since
UniFFI cannot lower `Option<()>`. Its bridge result method now returns `bool`,
`false` while it runs and `true` once it has completed, and its Kotlin and Swift
wrappers return `Boolean` / `Bool` instead of `Unit` / `()`.

Regenerate `common/src/long_operation.rs`, each feature's
`<feature>_controller.rs`, `frontend/src/commands/long_operation_commands.rs`
and, with the mobile bridge, `mobile_bridge/src/{backend,errors}.rs`,
`mobile_bridge/src/<feature>_commands.rs` and the Kotlin and Swift wrappers.
What to change in your own code:

- A loop that polls `get_<use_case>_result` and treats `Err` as fatal now ends
  on a failure or a cancellation, which is the point. If it reads the status
  first to tell them apart, that still works and is no longer needed.
- Code that relied on `Ok(None)` after a cancellation, or for an id it never
  started, must handle the error.
- Code that took `cancel_operation()`, or the `Cancelled` status read right
  after it, for the end of the work waits for the final event, the completion
  signal, or a result getter that no longer says "still running". An
  operation with a point of no return marks its errors past it with
  `past_no_return()`.
- Code that read the causes of a failure in its reason (earlier builds of this
  version put them there) reads the `detail` of `OperationError::Failed`, of
  the bridge's `OperationFailed`, or of the `Failed` event.
- Earlier builds of this version had `OperationError::Failed(reason)` and
  `MobileError::OperationFailed { reason }`: a `match` names the new `detail`
  field or ends with `..`, Swift binds `OperationFailed(let reason, let
  detail)` (or `_` for the second), and Rust code building an
  `OperationFailed` gives it a `detail`.
- A `match` on `MobileError` gains the `OperationCancelled` and
  `OperationNotFound` arms.

### Changed (C++/Qt): a long operation's end says how it ended, once

The C++/Qt `LongOperationManager` had the faults the Rust one had, and more:

- A cancel made an operation that returned a value `Cancelled`: it emitted
  `operationCancelled` and dropped the result, while the work was done.
- An operation that stopped as asked, by throwing, emitted `operationFailed`,
  not `operationCancelled`.
- Every failure's text was `"std::exception"`. The worker let the exception
  escape into `QtConcurrent::run`, which carries anything that is not a
  `QException` as a `QUnhandledException`, whose `what()` says nothing of the
  exception it holds.
- A failed or cancelled operation left no trace: `getResult()` returned
  `std::nullopt` and `isRunning()` `false`, as for an id never issued, so a
  caller polling could not tell "failed" from "still starting" or "unknown".
  The progress was dropped at the end, and a progress report delivered after
  the end was stored again and emitted after the final signal.
- The result of every completed operation was kept for the life of the
  manager unless the caller called `cleanupOperation()`, which nothing
  generated did.

It now follows the Rust rules, in Qt's terms:

- `cancelOperation()` is a request. It sets the cancel flag and nothing else:
  no signal, and the status stays `Running`. It returns `bool`, whether the
  operation was running (it returned `void`).
- How the operation ended is decided when `execute()` ends, and recorded on the
  manager's thread before the one final signal is emitted. A value returned is
  `Completed` with that result, cancel or not. An exception thrown after a
  cancel request is `Cancelled`, unless it is marked, which makes it `Failed`:
  the C++ counterpart of Rust's `past_no_return()`. In
  `long_operation/i_long_operation.h`, `rethrowPastNoReturn()` marks the
  exception being handled, keeping its type, text and causes;
  `throwPastNoReturn("message")` throws a new marked failure, with the
  exception being handled, if any, nested as its cause; `PastNoReturn` is the
  mark and `isPastNoReturn()` finds it, also under other exceptions. Any other
  exception, a `std::exception` or not, is `Failed`.
- A failure keeps the exception's `what()` as its `error` and, as its
  `detail`, that text followed by the text of each exception nested in it with
  `std::throw_with_nested`, joined by `": "`. An exception that is not a
  `std::exception` reads "an exception that is not a std::exception".
- `operationFailed` gains a third argument: `operationFailed(operationId, error,
  detail)`. A slot or lambda taking the first two still connects; a
  string-based `SIGNAL(operationFailed(QString,QString))` connection must
  name the third.
- The new `outcome(operationId)` returns an `OperationOutcome` Q_GADGET:
  `status` (`NotFound`, `Running`, `Completed`, `Cancelled`, `Failed`,
  `Forgotten`), `error`, `detail`, and the `running`, `completed`, `cancelled`
  and `failed` flags for QML. `isRunning()` is `status == Running`, so it stays
  `true` while a cancel request is pending. `getResult()` returns a value for a
  completed operation only.
- `getProgress()` returns `std::nullopt` until the first report, as before,
  and then the last report made while the operation ran. It is kept after the
  end (it used to be dropped there); a report delivered after the end is
  neither stored nor emitted, and none is emitted after the final signal.
- Ids are compared in the exact form issued (`"1"`): `" 1"` or `"01"` is an
  unknown id.
- The manager remembers how an operation ended, its result and its last
  progress until `cleanupOperation()`, and for the 64 most recently finished
  operations at most (`setFinishedRetention()`, `finishedRetention()`). An
  operation whose record was dropped is `Forgotten`, not `NotFound`.
  `cleanupOperation()` leaves a running operation alone. The bound must
  exceed the number of operations that can end before a receiver handles an
  end: a receiver connected directly reads the end its signal announces, one
  that gets the signal queued (another thread, or `Qt::QueuedConnection`)
  reads it later, and at retention 1 reads `Forgotten` once another operation
  has ended meanwhile. `operationCompleted` carries the result: a receiver
  that needs it takes it from the signal.
- A failure's `detail` goes on through causes that are not `std::exception`s:
  each such link reads "an exception that is not a std::exception", and the
  chain continues if it nests another exception.
- Destroying the manager still asks every running operation to stop and waits
  for it; no signal is emitted for those.

`startOperation()` takes an optional kind, which `operationKind()` returns;
the controllers pass `"<feature>.<use_case>"`. Each feature controller gains,
per long operation use case, `get<UseCase>Outcome(operationId)` and
`cancel<UseCase>(operationId)`, and so do the QML wrappers (`Q_INVOKABLE`)
and the QML mocks. These and `get<UseCase>Progress()` / `get<UseCase>Result()`
act only on operations of their own use case: another use case's operation is
`NotFound`, `std::nullopt` or not cancelled there (the progress getter used to
answer for any id), while it is recorded. A dropped record takes its kind with
it, so once forgotten any id the manager issued reads `Forgotten` in every
use case's `get<UseCase>Outcome()`: that it ended long ago is all that is
known. The Rust manager records no kind: a typed getter given another use
case's id answers that operation's state, and fails to read a result of
another type (the mobile bridge reports that as `OperationFailed`). A controller without a long operation manager returns an
empty id from the start method instead of dereferencing a null pointer. The
QML mocks return an operation id for a long operation now instead of a QCoro
task. The scaffold of
a long operation use case says to throw to stop, and marks everything after
its commit (the feature signal, the result) with `rethrowPastNoReturn()`: an
error there, with a cancel pending, used to read `Cancelled` though the data
was committed.

Regenerate `common/long_operation/{i_long_operation.h,long_operation_manager.h,long_operation_manager.cpp}`,
each `<feature>_controller.{h,cpp}` with a long operation, and the
`foreign_<feature>_controller.h` and mock `<Feature>Controller.qml` files. The
use case scaffolds are yours and are not rewritten: an existing use case gets
the post-commit mark only if you add it. What to change in your own code:

- An operation that returns early when it sees the cancel flag is now
  `Completed` with what it returned. Throw instead if the caller must see
  `Cancelled`; the scaffold's `catch (...)` rolls the transaction back.
- An operation that threw to stop was reported `Failed`; it is `Cancelled`
  now. Mark with `rethrowPastNoReturn()` the exceptions of work a cancel can no
  longer stop (after a commit, a file written), or they will be `Cancelled`
  too.
- Code that took `isRunning() == false` or `std::nullopt` from `getResult()`
  for "failed" reads `outcome()` instead.
- Code that read the result of an operation long after it ended calls it
  within the retention limit, or raises it with `setFinishedRetention()`.

### New entity option: `transient`, for rows the application does not save

The mobile bridge's auto-save listener is driven by
`frontend::flat_event::is_mutation()`, which counted the created, updated and
removed events of every entity. Nothing in the manifest could say that an
entity is session state the application's save never writes, so a search
filling its result rows, or a recent-files list being touched, asked for a save
of a document that had not changed. `undoable: false` is not that statement: a
progress history is not undoable and is still saved, and a project without
undo/redo has no undoable entity at all.

An entity may now declare it:

```yaml
  - name: SearchResult
    inherits_from: EntityBase
    undoable: false
    transient: true
```

`is_mutation()` returns `false` for the events of a transient entity. Nothing
else about the entity changes: same repository, controller, events and bridge
methods. See [Transient entities](manifest-reference.md#transient-entities).

A transient row usually has a saved owner, or a saved entity pointing at it,
and creating, removing or linking the row also emits that entity's `Updated`
for its relationship list. A kind cannot tell that event from a real update, so
the decision is taken on the whole event:

- `frontend::flat_event` gains `is_mutation_event(&FlatEvent)`: `is_mutation()`
  of the kind, less the `Updated` of a saved entity whose `data` names a
  relationship toward a transient entity (`"<Field>:<ids>"`, which the
  relationship setters have always put there). Call it where you called
  `is_mutation(&event.kind)` to decide on a save.
- The mobile bridge's auto-save listener decides the same way, in
  `mobile_bridge/src/events.rs` itself, from the manifest the bridge is
  generated from. It no longer calls `frontend::flat_event::is_mutation()`.
- The `Updated` a repository emits when an undo restore repairs a
  back-reference now carries `"<Field>:<ids>"` in `data` like the other
  relationship updates; it had no `data`. Regenerate
  `common/src/direct_access/*/*_repository.rs` to get it.
- `update_with_relationships` and `update_with_relationships_multi` emitted one
  `Updated` without `data` whatever had changed, so pointing a saved row at a
  transient one through them asked for a save. They now compare the row with
  what was stored. A row of which only relationships changed is announced per
  changed relationship, with `"<Field>:<ids>"` in `data`, as
  `set_relationship` emits; so is the undo of such an update. A row of which
  a scalar field changed, or nothing at all, gets the `Updated` without `data`
  as before, and in a `_multi` call those rows still share one event. The rows
  of a `_multi` call of which the same relationship changed share one event
  too: see [one event per changed relationship](#changed-a-multi-row-update-sends-one-event-per-changed-relationship). This is
  in the regenerated repositories too, and it applies with or without a
  transient entity: a listener that took every `Updated` of these calls to have
  no `data` now sees the relationship form for a relationship-only change.

- The option is optional and defaults to `false`: a manifest that does not use
  it generates the same `is_mutation()` as before. It is what takes the schema
  to **v7**, as `is_list` took it to v5 and `rust_teksilo` to v6: an older
  Qleany then says the manifest is newer than it supports, where it would
  otherwise fail schema validation on a key it does not know.
- New warning **W07**: a transient entity should be neither `undoable` (an undo
  history is made of edits to saved data) nor `only_for_heritage` (the flag is
  not inherited). An entity that is both gets both warnings.
- The manifest editor has a **Transient** checkbox on the entity form, and
  `qleany show entity` and `qleany list entities --format json` report the flag.
- To adopt it, add `transient: true` to the entities concerned and regenerate
  `frontend/src/flat_event.rs` and, with the mobile bridge,
  `mobile_bridge/src/events.rs`. The bridge file alone is enough for the
  auto-save listener.
- The listener still fires while a document is loaded or closed, since that
  creates and removes saved entities. Register it after the load, or ignore the
  calls made meanwhile.

---

## v2.0.2 to v2.1.0: Shared enum names, and Teksilo 0.29

**Qleany version**: 2.1.0

The manifest schema remains **v6**. A manifest that `qleany check` accepted and
that compiled before still does; one that reused an enum name did not compile,
and now either compiles or is refused by the new rule C50.

### Fixed: an enum name used by two entities generated two definitions

Every entity enum lands in one Rust module (`common::entities`) and one C++
namespace (`Common::Entities`), but each field emitted its own definition. Two
entities with a `status` field of enum `Status`, an entity using one enum on two
fields, or a child entity inheriting an enum field from a generated parent all
produced a second `pub enum Status` (rustc E0428) or `enum class Status` (a C++
redefinition), after a check that had reported the manifest valid. With the
mobile bridge on, the `MobileStatus` mirror was emitted once per entity too,
which uniffi refuses as a duplicate exported symbol.

An enum name now stands for one enum:

- Rust `common/src/entities.rs` defines each name once, and an entity's
  `dtos.rs` re-exports it once.
- The mobile bridge mirrors a shared enum in the module of its first entity in
  manifest order; the other modules reach it through `mobile_types`, as they
  already did for enums referenced by complex variants.
- C++ entity headers wrap each enum in an include guard named
  `<APP_SNAKE>_ENTITY_ENUM_<EnumName>`, so headers that share an enum can be
  included together. The definitions are identical, which the C++ one-definition
  rule requires.

Regenerate `common/src/entities.rs`, `direct_access/src/*/dtos.rs` and, with the
mobile bridge, `mobile_bridge/src/*_commands.rs` (Rust), or
`src/common/entities/*.h` and `src/direct_access/*/dtos.h` (C++/Qt). A manifest
without shared enum names regenerates the Rust files unchanged; the C++ entity
headers gain the guards.

### New check: C50, one enum name with two lists of values

`qleany check` gains a critical rule:

> **C50** — An enum_name used by several entity fields, or by several DTO fields
> of one feature, must declare the same enum_values each time

Since one definition is generated per name, a second declaration with other
values would be silently lost. The comparison is exact and ordered: the order
sets the default variant and, in C++, the integer values. DTO enums are compared
within a feature only, because each feature generates its own module, so two
features may still give one name different values.

```
Entity 'Task', field 'project_status': enum 'ProjectStatus' declares values [Active, Done], but Entity 'Project', field 'status' declares [Active, OnHold, Completed, Archived]; every use of an enum name must declare the same values
```

### Changed: generated Teksilo projects depend on teksilo 0.29.1

The generated `teksilo_ui/Cargo.toml` asked for `teksilo = "0.14.3"`, so a new
project started on a release fifteen minors old. It now asks for `0.29.1`, and
the generated Teksilo code builds and passes its headless test on it. An
existing project keeps its own `Cargo.toml`, which is yours once you have edited
it: bump the version there when you are ready to move your hand-written UI code
to 0.29.

---

## v2.0.1 to v2.0.2: Undo fixes in the generated Rust code

**Qleany version**: 2.0.2

The manifest schema remains **v6** and no manifest edit is needed. Regenerate
`common/undo_redo.rs` and its tests, `common/tests/undo_redo_tests.rs`, which
are in file group `base`, and
`common/direct_access/use_cases/set_relationship.rs` and
`move_relationship.rs`, which are in file group `entities`.

### Fixed: cancelling a nested composite dropped the enclosing group

`UndoRedoManager::cancel_composite` undid and dropped the whole composite in
progress at any depth. A caller that opens its own group inside another one,
such as an editor's edit block around a delete-then-insert that cancels its
group on failure, lost the enclosing group's earlier commands as well. The
manager was then left with a nesting level but no group and no target stack,
so the rest of the enclosing group's commands went onto the undo stack as
separate entries.

A cancel now takes back only what its own level added: those commands are
undone, newest first, and dropped, along with any name that level gave the
group. The enclosing group stays open and is recorded by its own
`end_composite`. Every command of the level is offered its undo even when one
fails, and the first failure is logged. Cancelling the outermost level behaves
as before.

### Fixed: the second redo of a relationship change did nothing

`UndoableSetRelationshipUseCase` and `UndoableMoveRelationshipUseCase` popped
what they re-applied on redo, while undo pushed nothing back. After undo, redo,
undo, the next redo was a silent no-op and the relationship kept the value the
second undo had put back. Undo now reads the current list before restoring the
earlier one and keeps it for redo, as the update use cases do. Redo puts back
that list: for a move it no longer replays the move, so a write made to the
same list after the move and before the undo is restored along with it.

---

## v2.0.0 to v2.0.1 — Relationship checks stop walking the store

**Qleany version**: 2.0.1

The manifest schema remains **v6** and no manifest edit is needed. Regenerate
`common/database/hashmap_store.rs` together with every
`common/direct_access/{entity}/{entity}_table.rs`: the store is in file group
`base` and the tables in `entities`, so regenerate both groups, or run
`qleany generate` with no target. The `{entity}_repository.rs` files are
unaffected.

### Fixed: bulk creation was quadratic in the generated Rust store

v2.0.0 enforced single ownership on one-to-one, one-to-many and ordered
one-to-many relationships by copying the targets of every other row of the
relationship into a set on each write. It did so even for a write with no
target at all, such as creating an entity whose list fields are empty. Creating
N rows one at a time, as a project load or an import does, therefore cost
O(N²).

Each junction of such an exclusive relationship now keeps a reverse index, from
target to the source holding it. A write is checked with one lookup per target
it carries, however large the relationship is, and a write that carries no
target does not read the junction at all. The one-to-one checks in `create` and
`update_with_relationships` read the same index instead of walking the rows,
and deleting an entity removes it from an exclusive relationship's rows without
visiting the others. Accepted and refused writes, and their error messages, are
exactly those of v2.0.0, including transfers between sources replaced in the
same batch.

Measured on the generated example, creating tasks one at a time and giving
each its own comment, in one transaction:

| Tasks  | v2.0.0 debug | now, debug | v2.0.0 release | now, release |
|--------|--------------|------------|----------------|--------------|
| 1,000  | 0.50 s       | 0.014 s    | 0.052 s        | 0.005 s      |
| 4,000  | 7.5 s        | 0.033 s    | 0.87 s         | 0.012 s      |
| 16,000 | 119 s        | 0.13 s     | 16.6 s         | 0.046 s      |

### What changes for hand-written code

The `jn_*` junction fields of `HashMapStore`, and of `HashMapStoreSnapshot`,
now have the type `HashMapJunction` instead of
`im::HashMap<EntityId, Vec<EntityId>>`. Its rows are private, so nothing can
change them without updating the index. Code that only reads a junction keeps
compiling: `get`, `iter`, `keys`, `values`, `contains_key`, `len` and `is_empty`
keep their signatures. `insert` and `remove` still replace or drop one source's
row, and now update the index as well. Code that assigned a whole map to a
junction, called `get_mut` or `entry` on one, or named the old type, must go
through those methods instead:

```diff
- store.jn_tag_from_workspace_tags.write().unwrap().get_mut(&id).unwrap().push(tag);
+ let mut jn = store.jn_tag_from_workspace_tags.write().unwrap();
+ let mut tags = jn.get(&id).cloned().unwrap_or_default();
+ tags.push(tag);
+ jn.insert(id, tags);
```

Writing a junction directly still bypasses the relationship checks, as it did
before; only the repository and table APIs validate a write.

`HashMapStore` implements `Default` by hand instead of deriving it, since each
junction is built exclusive or shared from its relationship type.
`HashMapStore::new()` and `HashMapStore::default()` behave as before.

`HashMapStore::check_junction_indexes()` rebuilds every index from its rows and
returns the first difference it finds. It walks the whole store, so call it from
tests rather than on a write path. The generated `hashmap_store.rs` also ends
with a `#[cfg(test)]` module that runs random sequences of writes against the
v2.0.0 check and compares both answers.

---

## v1.12.0 to v2.0.0 — Teksilo editor and stricter relationships

**Qleany version**: 2.0.0

The manifest schema remains **v6**. The major version reflects the removal of
Qleany's legacy Slint application and breaking generated Rust relationship APIs.
Existing v6 manifests need no schema migration; review the relationship changes
below before regenerating an existing project.

### Qleany's legacy Slint application removed

Qleany's editor now uses Teksilo exclusively. The legacy `crates/slint_ui`
application and `qleany-slint` binary have been removed; use `cargo run --release`
or the `qleany` binary instead. Qleany's own manifest disables `rust_slint` so
regeneration does not recreate the retired application. The `rust_slint` target
and templates remain available for generated user projects.

### C++/Qt query lifetime and shutdown fix

Regenerate the C++/Qt undo/redo infrastructure to pick up the query lifetime
fix. Shared queries no longer also belong to a Qt parent, preventing an invalid
free when a pending query outlives its handler. Concurrent queries are tracked
individually, and each awaiting coroutine resumes only for its own completion.
Pending query completion is also safe after the undo/redo system is destroyed.
No manifest changes are needed.

### Breaking: Rust relationship constraints and Teksilo weak lists

Regenerate the Rust infrastructure and Teksilo models together. Schema v6 and
valid manifests remain unchanged; the generated APIs now reject operations that
previously produced inconsistent relationships.

- Unordered and ordered one-to-many relationships enforce a single source per
  target, independently of `strong`. Use `many_to_many` for shared references.
  Keep a separate strong owner for shared entities.
- Relationship writes reject duplicate target IDs instead of storing duplicate
  links. Deduplicate imported data before submitting it. Failed batches are
  atomic; valid transfers may clear the old source and set the new source in the
  same replacement batch.
- `move_relationship` works only for `ordered_one_to_many`, with distinct IDs
  already attached to that source. To attach or detach, use `set_relationship`;
  do not use a move as insertion. Unordered iteration order is not guaranteed.
- A Teksilo list only gets `create()`, `update()` and `remove()` when it represents
  the target's exact strong owning field. Weak lists no longer accidentally get
  these methods when another field of the same source type owns the target.
  Replace weak-list mutations with frontend relationship commands; use the
  target's update command to edit its data. Deleting a target is different from
  unlinking it and must be an explicit target deletion.

Qleany's own `UseCase.entities` field is now `many_to_many`: several use cases
can reference the same entity. Its generated Teksilo model no longer offers
reordering. No feature entity references are removed by this correction.

Run `qleany check` before regeneration:

- **C49:** `many_to_one` and `many_to_many` must have `strong: false`.
- **W06:** multiple strong owning fields on one parent type make the generated
  creation API ambiguous. Prefer one owning field, or create an orphan and
  explicitly attach it to the desired field. Existing manifests using this
  pattern remain supported.

The editor now validates ownership and cycles against the current field values.
Changing a relationship target or strength updates these diagnostics without
closing and reopening the manifest.

Previously generated Rust stores could contain duplicate links or a child under
multiple one-to-many sources. Audit application persistence/imports, choose the
correct owner and remove duplicate links before loading them through the stricter
APIs. Removing a former owner before resolving shared strong ownership can delete
the child. Existing stored data is not rewritten automatically by regeneration.

Saving an incomplete Entity field with no valid referenced entity now returns an
error and preserves the existing manifest file instead of panicking.

### Editor save and close behavior

Text edits enable Save immediately, and saving includes text still being edited.
The title-bar close button offers Save, Discard and Cancel for unsaved work.
Save failures remain visible and block closing until the error is resolved or
the user explicitly discards the changes.

---

## v1.11.0 to v1.12.0 — Teksilo becomes a Rust UI target (schema v6)

**Qleany version**: 1.12.0

### What changed

A new UI flag, `rust_teksilo`, generates `crates/teksilo_ui/` — a complete Teksilo
desktop application over the same `frontend` crate the other Rust targets use. See
`qleany docs manifest` for what it emits.

Schema goes to **v6**. The change is additive, so an existing manifest needs no
edit: `qleany` migrates a v5 manifest in memory on load, and rewrites the version
the next time it saves.

```yaml
ui:
  rust_cli: true
  rust_teksilo: true
  rust_slint: false
```

### Breaking: the generated Slint binary is renamed

A Slint project's executable is now **`{app_snake_name}-slint`** rather than
`{app_snake_name}`. The package name is unchanged, so nothing that *depends* on
the crate moves — only the produced binary.

This is forced by coexistence. The Slint package is named after the application,
so Cargo derived a binary of the same name; the Teksilo crate's binary wants that
name too. Two binaries with one name is an output-filename collision that fails
`cargo build --workspace`.

Update anything that names the executable:

```diff
- cargo run --bin my_app
+ cargo run --bin my_app-slint
```

```diff
- ./target/release/my_app
+ ./target/release/my_app-slint
```

`cargo run` alone is unaffected: `default-members` picks one frontend for you, in
the order teksilo > slint > cli.

### Breaking for older Qleany

A manifest saved at v6 is rejected by Qleany ≤ v1.11.0 with *"Manifest schema
version 6 is newer than supported version 5"*. Keep a v5 copy if an older
generator still has to read it.

### Breaking: mobile feature DTO and enum types are namespaced by feature

A mobile type generated from a **feature** use case now carries the feature name:

```diff
- MobileCreateProjectDto          // from project_management
+ MobileProjectManagementCreateProjectDto

- MobileProjectStatus             // from a project_management DTO
+ MobileProjectManagementProjectStatus
```

Types generated from an **entity** are unchanged — `MobileProjectDto`,
`MobileCreateProjectDto` (the direct-access one), `MobileProjectStatus` (the
entity enum) all keep their names.

**Why.** An entity and a feature legitimately declare different types of the same
name: the direct-access CRUD contract and a use-case boundary contract. That
distinction is the architecture working — a feature's DTO is free to diverge from
the entity it was modelled on. But uniffi has one flat namespace and, in 0.31, no
attribute to rename an exported type, so the Rust type name *is* the exported
name and it has to be unique crate-wide.

Before this change the two collided. `MobileProjectStatus` and
`MobileTaskDifficulty` failed to link at all; `MobileCreateProjectDto` degraded
more quietly to an ambiguous glob re-export, leaving the name unusable from the
crate root. Generated mobile projects were broken either way.

The feature side is prefixed rather than the entity side because entity types are
the stable direct-access surface and fewer names move. It is applied to **every**
feature type, not only the colliding ones: a collision-triggered rename would
silently move an already-shipped type the day an entity gained a same-named DTO.

Update call sites mechanically — the feature name in PascalCase goes between
`Mobile` and the type name.

### Breaking: generated Rust collections use real English plurals

The Rust generator named every generated collection by appending `s` to the
entity's snake_case name. It now runs the same English pluralizer the C++
generator uses, so an entity `Entity` gets `entities` where it used to get
`entitys`, and `Category` gets `categories` rather than `categorys`. **No
manifest change**: the schema stays at v6 and nothing in the YAML moves.

A generated project was already inconsistent with itself over this. Its `macros`
crate carries a real pluralizer, so the unit-of-work method it emits for `Entity`
takes a parameter named `entities` — one crate away from a store field spelled
`entitys`.

**What actually breaks.** `HashMapStore`'s per-entity fields are `pub`, and the
struct is public as `common::database::hashmap_store::HashMapStore`. Hand-written
code that reaches a table off the store has to follow the rename:

```diff
- let count = store.entitys.read().map(|m| m.len()).unwrap_or(0);
+ let count = store.entities.read().map(|m| m.len()).unwrap_or(0);
```

`HashMapStoreSnapshot`'s table fields have been `pub(crate)` since v1.8.0, so
their renames are invisible outside the `common` crate.

Only an entity whose correct plural is not *name* + `s` moves at all. Across
every manifest in this repository that is exactly three names:

| Entity            | Before                | After              |
|-------------------|-----------------------|--------------------|
| `Entity`          | `entitys`             | `entities`         |
| `Category`        | `categorys`           | `categories`       |
| `ProjectSettings` | `project_settingss`   | `project_settings` |

`ProjectSettings` is the odd one out: `settings` is already plural, so the
pluralizer leaves the word alone instead of suffixing it a second time. Every
other entity name in the examples — `Root`, `Car`, `Customer`, `Task`, `Tag`,
`UseCase`, `TeamMember`, `EntityA` … — generates exactly the identifier it did
before.

Qleany's own tree never reaches into `.store.` from hand-written code, so the
practical blast radius is small; it is still a real rename of a public field for
anyone whose code does.

**The regeneration trap.** `hashmap_store.rs` is in file group **`base`**, while
`{entity}_table.rs` and `{entity}_repository.rs` — which are what *read*
`store.{plural}` — are in group **`entities`**. Regenerate one group without the
other and you rename the struct fields without updating their readers, or the
reverse; either way the project stops compiling, on errors that point at the
readers rather than at the rename. Regenerate both, or just let `qleany generate`
pick up everything that changed:

```bash
qleany generate                 # everything modified or new — the safe option
qleany generate group base      # only half of the rename
qleany generate group entities  # only the other half
```

### Also changed: C++ generated identifiers

Both generators now share one pluralizer, and it gained two rules the C++ copy
did not have.

**It knows which words are already plural** — `settings`, `preferences`,
`credentials`, `permissions`, `statistics`, `analytics`, `metadata`, `news`, and
the plural half of the irregular table (`children`, `people`, `data`,
`indices`, …) — and leaves them alone rather than suffixing them a second time.

**It splits PascalCase, not just snake_case.** This is the rule that makes the
first one reach C++ at all. The Rust generator passes snake_case names, so
splitting on `_` was enough to find the word to pluralize; the C++ generator
passes the entity name verbatim, so `ProjectSettings` was looked up whole,
matched nothing, and fell through to the suffix rule. Only the final word is
pluralized now, whichever convention names it:

| Entity            | C++ before            | C++ after         |
|-------------------|-----------------------|-------------------|
| `ProjectSettings` | `projectSettingses`   | `projectSettings` |
| `MenuChild`       | `menuChilds`          | `menuChildren`    |
| `DataSeries`      | `dataSerieses`        | `dataSeries`      |

A run of capitals is still one word, so `HTTPRequest` stays `HTTPRequests`.

Separately, four sites in the generated list model built a plural by appending
`s` to the entity name instead of using the plural the view model already
carried, so `fetch{Entity}sTask` becomes `fetch{Entity}iesTask`. That one lands
in a `.cpp`, and it changes for ordinary names too — an entity `Entity` moves
from `fetchEntitysTask` to `fetchEntitiesTask`.

None of this requires a caller to change: the renamed identifiers are either
positional parameters, private `m_` members, or function-local variables. But a
regeneration diff will show them, in both headers and sources.

### New check: C48, two entities that generate one collection name

`qleany check` gains a critical rule:

> **C48** — Entity names must not pluralize to the same generated collection name

Appending `s` was injective; real pluralization is not. `Base` and `Basis` both
give `bases`, `Setting` and `Settings` both give `settings`, `Child` and
`Children` both give `children`. Two entity names that C04 accepts as distinct
can now land on one generated identifier, which rustc rejects inside generated
code with nothing pointing back at the manifest that caused it. C48 catches it
at the manifest instead:

```
Entities 'Base' and 'Basis' both generate the collection name 'bases'; rename one of them
```

Entities marked `only_for_heritage: true` are skipped — the generators never
materialize them, so they own no collection.

### Also changed: generated dev builds carry line tables only

The generated workspace root `Cargo.toml` now emits a dev profile alongside the
release one:

```toml
[profile.dev]
debug = "line-tables-only"
split-debuginfo = "unpacked"
```

Debuginfo, not code, dominates the disk footprint of a project that pulls in a
large dependency tree, which in practice means a Teksilo one. Measured on
`examples/rust/full`, the demo binary was 685 MB, of which 557 MB (81%) was
debug sections, and the build tree had reached 22 GB. The same binary is 203 MB
afterwards, and a clean build of the same tree 7.8 GB.

`line-tables-only` keeps exactly what a bug report needs, `file:line` in panic
messages and backtraces, and drops only the variable and type information a
*step-debugger* wants. To run one crate under gdb or lldb, override that crate
rather than editing the shared line:

```toml
[profile.dev.package.<crate>]
debug = 2
```

**This one is worth a look before you regenerate.** The root `Cargo.toml` is an
**Aggregate** file, so a plain `qleany generate` rewrites it: the profile lands
on an existing project at its next regeneration, and any `[profile.dev]` you had
added there by hand is replaced. Diff the file first if you have been
maintaining it.

### Other generator fixes in this release

These change generated output, but need no action from you:

- Generated DTOs and repositories no longer call `.clone()` on `Copy` fields, so
  generated code no longer trips `clippy::clone_on_copy`. If you suppressed that
  lint for generated code, you can drop the suppression.
- The mobile bridge handles `FlatEventKind::UndoStackChanged`, which v1.11.0
  added without updating the bridge — generated iOS/Android projects had stopped
  compiling.
- The mobile bridge crate gains a `lib` crate-type alongside `cdylib`/`staticlib`,
  so its own generated integration test can link it.
- That test suite now compiles and passes. It never had: it was handed an `Arc`
  where `set_event_listener` takes a `Box`, and nothing built it.

---

## v1.10.0 to v1.11.0 — Undo entries gain identity: sequences, labels, an untracked stack

**Qleany version**: v1.11.0

### What changed

Template-only release: no manifest schema change. The undo/redo manager grows the four
things an application needs before it can offer *one* Undo command over the whole app rather
than a per-feature button, and every one of them was a real defect somewhere first.

**1. Entries are identified.** `UndoRedoManager` now stores an `UndoEntry { command, seq }`
rather than a bare `Box<dyn UndoRedoCommand>`, and mints a process-unique sequence for each
push. Read the one just created with `last_pushed_seq()`, and hand it back later to:

```rust
pub fn undo_if_head(&mut self, stack_id: Option<u64>, seq: u64) -> Result<UndoStatus>
pub enum UndoStatus { Undone, Superseded, Empty }
```

This exists because *"Undo"* on a toast is offered **for one operation**, and the stack keeps
moving underneath it — an autosave, a second window, a background job. Plain `undo()` pops
whatever is on top, so the button silently reverses the wrong thing while the user believes
they took back what the toast named. `undo_if_head` refuses instead.

Also new, alongside: `head_seq(stack_id)` and `get_redo_stack_size(stack_id)`.

**2. Commands can name themselves.**

```rust
pub struct UndoLabel { pub subject: &'static str, pub action: &'static str }

trait UndoRedoCommand {
    fn label(&self) -> Option<UndoLabel> { None }   // defaulted — existing impls compile
}

// on the manager
pub fn undo_label(&self, stack_id: Option<u64>) -> Option<UndoLabel>
pub fn redo_label(&self, stack_id: Option<u64>) -> Option<UndoLabel>
```

Deliberately a **machine key**, not a sentence: generated code knows nothing about locales
and must not carry an application's wording. The application maps `("binder_item", "remove")`
to its own translation. A group names itself through
`begin_composite_labeled(stack_id, label)` or `CompositeCommand::labeled` — a composite's
constituent labels describe its parts, so a menu built from them reads *"Undo update"* for
what the user experienced as one act.

**3. `UNTRACKED_STACK_ID` — a write that must happen and must not be history.**

```rust
pub const UNTRACKED_STACK_ID: u64 = u64::MAX;
```

The generated commands always push; `stack_id: None` resolves to the global stack `0` rather
than opting out. So the only way to keep a mirrored buffer, a cache line or an index rebuild
out of the user's history was to push it somewhere and clear that somewhere afterwards —
which nobody remembers to do, and which is why stack 0 grows forever in most consuming
projects. Passing this id drops the command at the door. `begin_composite` on it is refused
with an error: a group whose commands are dropped could never be undone.

**4. A bound, and a way to break a merge.**

```rust
pub fn set_undo_limit(&mut self, limit: Option<usize>)  // None = unbounded, the old behaviour
pub fn undo_limit(&self) -> Option<usize>
pub fn seal_head(&mut self, stack_id: Option<u64>)
```

Undo history was unbounded, and every entry can pin an `EntityTreeSnapshot`. `seal_head`
closes the top entry to merging: merging decides on the *shape* of two commands — adjacent,
close in time — and cannot see that something unrelated happened between them, so a caller
that knows a dividing line was crossed says so.

**5. Events say which stack, and announce growth.**

`UndoRedoEvent` gains `StackChanged` — a command pushed, a command merged, a stack cleared —
and **every** variant now carries the stack id in `Event::data`. Before this, a UI could
learn that history had been *consumed* but never that it had been *created*, so an Undo menu
row had nothing to react to and had to be polled; and a process holding one stack per open
document could not tell whose history had moved. `FlatEventKind` gains the matching
`UndoStackChanged`, which `is_mutation` reports as `false` like its siblings.

**6. Four fixes in the same code, each of which was a live bug.**

- **`end_composite` now releases the composite's target stack.** `begin_composite` refuses a
  stack other than the one already open, and only `cancel_composite` ever cleared
  `composite_stack_id` — so once a group had *ended* normally on stack A, every later
  `begin_composite` on any other stack returned
  `"Cannot begin a composite on a different stack while another composite is in progress"`,
  for the life of the manager. In a process holding one stack per open document, the first
  document to group anything was the only one that ever could again. `clear_all_stacks`
  cleared the label and the in-progress group but had the same omission, and now clears it too.
- **`last_pushed_seq()` reports `None` on every path that records nothing** — a command folded
  into an open composite, a group that closed empty, a group whose stack had been removed, a
  cancelled group, and a push to a missing stack. It used to keep whatever it last held, which
  is worse than wrong: the number it hands back names an *earlier* entry that is still the
  head, so `undo_if_head` — the mechanism that exists to stop a toast reversing the wrong
  thing — cheerfully undoes it. Read it straight after the call that pushed, as its contract
  says.
- **`push_entry` on a missing stack stores nothing, so it now mints no sequence and emits no
  `StackChanged`.** It used to announce a change to a stack that does not exist.
- **`AppContext::new` injects the event hub into the undo manager**, beside the long-operation
  manager. It was previously injected lazily by whichever of `undo`/`redo`/`begin_composite`/
  `end_composite`/`cancel_composite` ran first — and *nothing pushes through those*, so on a
  context where the user had only ever edited, every `StackChanged` was emitted into a `None`
  hub and dropped. A subscriber cannot learn that "can undo" just became true from an event
  first delivered after the first undo.

### What you must do

**Regenerate, then check three things.**

1. **`add_command_to_stack` still returns `Result<()>`** and every generated controller is
   unchanged, so the 200-odd push sites need no edits.

2. **A hand-written `impl UndoRedoCommand`** compiles untouched — `label` is defaulted. Add
   it where you want a menu to name the command; a feature use case should use
   `UndoLabel::act("trash_binder_items")`, since its subject *is* the act.

3. **⚠ Check whether your copies of `event.rs`, `flat_event.rs` and
   `frontend/commands/undo_redo_commands.rs` are hand-edited before regenerating them.**
   This bit us in a real project: one consumer had switched `event.rs` to
   `parking_lot::Mutex` and its command facade to `lock()` rather than `lock_or_recover`, and
   its `flat_event.rs` carried a use case the manifest had since lost — so regenerating any
   of the three would have reverted working code or silently deleted a variant. Run
   `qleany diff <path>` on each and hand-apply the two new lines where the file has drifted.
   Only `common/src/undo_redo.rs` and `common/tests/undo_redo_tests.rs` are safe to
   regenerate blind.

4. **The generated undo tests were stale and are now fixed.** They called
   `manager.begin_composite(None)` without `.unwrap()`, from before that method returned
   `Result` — so regenerating `common/tests/undo_redo_tests.rs` used to break the build under
   `-D warnings`. It no longer does, and the file gains coverage for the untracked stack,
   sequences, labels, composite naming, the entry limit, `seal_head` and multi-stack
   isolation (which nothing tested before).

### What did not change

`undo`, `redo`, `can_undo`, `can_redo`, `add_command`, `add_command_to_stack`,
`begin_composite`, `end_composite`, `cancel_composite`, `clear_stack`, `clear_all_stacks`,
`create_new_stack`, `delete_stack` and `get_stack_size` all keep their **signatures**. `None`
still means stack `0`; `undo()` on an empty stack is still a successful no-op, which is why
`undo_if_head` returns a status rather than a `bool`.

Their *behaviour* is unchanged too, with the four exceptions in point 6 above — all of which
are corrections, not choices. If your application worked around the composite-target lockout
(by cancelling instead of ending a group, say, or by keeping one manager per document to avoid
it), that workaround is now unnecessary; leaving it in place is harmless.

---

## v1.9.0 to v1.10.0 — Generated code stops panicking, and passes `-D warnings`

**Qleany version**: v1.10.0

### What changed

Template-only release: no manifest schema change, no API surface added or removed. Two
themes, both of which show up the moment you regenerate.

**Panics become errors.** Every unit-of-work method already returned `Result`, yet the
templates reached for `.expect("Transaction not started")` and
`.read()/.write()/.lock().unwrap()` throughout — 969 non-test sites in a consuming project of
moderate size. They landed in the worst place: a use case running as a long operation on a
background thread, where `LongOperationManager`'s `catch_unwind` reports a failure as `Failed`
only if the failure is an `Err` and not a process-killing panic.

- `entity_units_of_work` gains a file-local `no_transaction()` helper and propagates a missing
  transaction with `.ok_or_else(no_transaction)?` instead of `.expect(...)`.
- `common_entity_repository`, `common_entity_table` and `hashmap_store` take every store lock
  through `read_or_recover` / `write_or_recover`, which already existed next to them but were
  wired into only the snapshot paths.
- The four `frontend_*` templates, `feature_use_case_uow` and `common_event` go through
  `lock_or_recover` — **now `pub`** (`common::long_operation::lock_or_recover`), where it was
  private before, and it now calls `clear_poison()` like its `RwLock` siblings instead of
  leaving the flag set for the next plain `.lock().unwrap()` to trip on.
- `macros_direct_access` gets both fixes inside its `quote!{}` bodies, which matter most:
  that code is emitted into *every* consumer's UoW.

Three latent bugs fixed alongside:

- `create` / `update` / `update_with_relationships` `.unwrap()`ed the row `*_multi` had just
  returned; a broken store contract now fails the one call that noticed, as
  `RepositoryError::Other`, rather than aborting.
- `HashMapStore::restore_savepoint` panicked on a missing savepoint, and it is reached from
  `Transaction`'s **`Drop`-time rollback** — where a panic aborts the process whatever the
  panic strategy. `UndoRedoManager::end_composite` did the same over a lost undo entry. Both
  now `debug_assert!` in debug and degrade in release, matching `write_guard::acquire`'s
  existing shape.
- The macro crate's `pluralize` indexed `chars().nth(word.len() - 2)` — mixing byte and char
  counts — and sliced `&word[..len - 1]`. Any non-ASCII entity name ending in `y` panicked at
  macro-expansion time.

`direct_access_lib` and `macros_lib` now carry
`#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`. Both crates generate at
zero panic paths outside tests; keeping the lint in the template rather than in the consuming
project is what keeps it that way across regeneration.

**Generated code passes `cargo clippy -- -D warnings`.** Six lints fired in every generated
project, which is a red CI for any consumer gating on warnings:

- `common_entity_table`, leaf branch: dropped the dead `RepositoryError` and `EntityId`
  imports (`impl_leaf_entity_table!` names both through fully-qualified `$crate::` paths). Two
  unused-import errors per leaf entity. The relationship branch keeps them — its expanded code
  names them unqualified.
- `common_entity_table` imported `delete_from_backward_junction` unconditionally, leaving a
  dead `use` on any trunk entity that nothing points at — `Root`, in practice. A v1.9
  regression: v1.8 emitted the import list conditionally and v1.9 lost the condition.
- `write_guard`: `assert!(cfg!(debug_assertions), ..)` asserts on a compile-time constant
  (`assertions_on_constants`), restated as `if !cfg!(..) { panic!(..) }`. The check is what
  proves the build profile and the observed contention behaviour agree, so it is kept.
- `hashmap_store` and `common_da_use_cases_create`: nested `if let` blocks became let-chains
  (`collapsible_if`; generated crates are edition 2024, so they are available), and
  `!(a && !b)` became `!a || b` (`nonminimal_bool`).
- `entity_controller`: the undoable `move_relationship` takes eight parameters — six of its own
  plus the `undo_redo_manager`/`stack_id` pair every undoable controller carries — and now
  carries `#[allow(clippy::too_many_arguments)]`. Allowed rather than restructured: bundling
  the arguments into a struct would obscure the correspondence with the use case it forwards to
  and change the call shape for every consumer, to satisfy a threshold of seven. Emitted only
  for undoable entities; the non-undoable variant takes six.

### Behavioral changes

- **Out-of-order UoW use now returns an error instead of panicking.** Calling a UoW method
  before `begin_transaction` yields `Err("unit of work used before begin_transaction …")`.
  Code that relied on the panic — a test asserting `#[should_panic]`, or a `catch_unwind`
  around a controller call — sees an `Err` instead.
- **A panicking long operation is reported, not fatal.** This is the practical payoff: the
  failure paths above now reach `catch_unwind` as `Err` values, so the operation settles as
  `Failed` with a message rather than killing the process.
- **Poison recovery is permanent.** `lock_or_recover` clears the poison flag, so one panicking
  thread no longer leaves every later plain `.lock().unwrap()` in your own code panicking on
  the same mutex.
- **`restore_savepoint` on a missing savepoint is a no-op in release** (the store stays as it
  is) and a `debug_assert!` failure in debug. Same for `end_composite` on a stack that was
  removed while a composite was open: the grouped commands stay applied, they just are not
  undoable as a unit.
- **Non-ASCII entity names ending in `y` now compile.** Previously the plural form panicked
  during macro expansion.
- **No behaviour change from the clippy fixes** — they change the shape of the emitted code,
  not what it does.

### How to upgrade

1. **Regenerate everything.** This release touches templates across all four groups, so a
   whole-project regeneration is the cheapest path. If you regenerate selectively, the
   affected outputs are: `hashmap_store.rs`, `long_operation.rs`, `undo_redo.rs`,
   `database/write_guard.rs`, `event.rs`, entity table files (`*_table.rs`), entity repository
   files (`*_repository.rs`), entity unit-of-work files (`*_units_of_work.rs`), entity
   controllers (`*_controller.rs`), the generated `create.rs` use case, feature use-case UoWs
   (`*_uow.rs`), the `macros` crate, and `frontend/src/commands/*`.
2. **Rebuild the macros crate.** `macros_direct_access` changed substantially; a stale build
   cache will keep emitting the old panicking bodies into your UoWs.
3. **Hand-written units of work**: replace `self.transaction.lock().unwrap()` with
   `common::long_operation::lock_or_recover(&self.transaction)`, and
   `.as_ref().expect("Transaction not started")` with
   `.as_ref().ok_or_else(|| anyhow!("no transaction is open on this UoW"))?`. Note the `?`
   needs a `let` binding first — `&expr?` type-checks the `?` against the expectation from `&`,
   so the inline form asks for `Transaction` and gets `&Transaction`, which `.expect()` had
   been hiding behind an autoderef coercion.
4. **Hand-written code holding store locks**: prefer `read_or_recover` / `write_or_recover`
   (`common::database::hashmap_store`, crate-internal) and the now-public
   `common::long_operation::lock_or_recover` over `.unwrap()`, so a poisoned lock degrades
   instead of cascading.
5. **Tests asserting a panic** on out-of-order UoW use or a missing savepoint must assert on
   the `Err` / no-op instead.
6. **If you gate CI on `cargo clippy -- -D warnings`**, it should now pass without per-project
   `allow`s. Any `#![allow(...)]` you added to a generated crate to work around the six lints
   above can be removed.

---

## v1.8.0 to v1.9.0 — Concurrency hardening: write guard, frozen reads, blocking waits

**Qleany version**: v1.9.0

### What changed

This release closes several gaps that only appear once an application runs more than one
thing at a time — a second project opened in the same process, a long operation reading on a
background thread while the UI thread writes, or a caller that needs a long operation's
result. None of them change the manifest schema.

**Single-write-transaction guard (new generated file).** `Transaction::begin_write_transaction`
takes a *whole-store* savepoint, and `rollback`/`Drop` restore it wholesale. That is correct
for one writer, and silently wrong for two: a second write transaction opened concurrently on
the same store would roll back to a savepoint taken before the first one's edits existed,
erasing them with no error and no event. Nothing enforced the assumption. A new
`crates/common/src/database/write_guard.rs` emits a `WriteTransactionGuard` — RAII, keyed per
store by `Arc` pointer identity, recording the holding thread and call site. Every generated
write unit of work now acquires it as the first statement of `begin_transaction` and releases
it on `commit`/`rollback`, so a new entity or use case picks the guard up the moment it is
generated. It is generated unconditionally — there is no manifest flag to opt out of an
invariant the generated transaction layer already depends on.

**Blocking waits for long operations.** `LongOperationManager` spawned a thread per operation
and stored its result but exposed no way to block until that happened, so callers polled on a
timer — putting a sleep-interval floor under every call however trivial the work. New
`OperationCompletion` (a `Mutex<HashSet<String>>` + `Condvar`) with
`LongOperationManager::completion_signal()` and `wait_for_operation(id, timeout)`. Each worker
publishes its id **last** — after storing the result, emitting the event and writing the final
status — so a woken waiter always observes a fully-settled operation.

**Frozen read transactions.** `HashMapStore::freeze()` captures an atomic, isolated view of
the store (O(1) — it holds every table lock for one instant and clones `im::HashMap` handles),
and `Transaction::begin_frozen_read_transaction` reads through it. Intended for long-operation
readers that walk the entity tree on a background thread while the UI thread keeps writing.

**Panic safety and lock-poison recovery.** `LongOperation::execute()` is wrapped in
`catch_unwind`, so a panicking operation is reported `Failed` instead of being left stuck
`Running` forever. The store's restore paths use new poison-tolerant `read_or_recover` /
`write_or_recover` helpers that call `clear_poison()`, so recovery is permanent rather than
one-shot and a poisoned table lock can no longer turn a `Drop`-time rollback into a
double-panic.

**Cross-cutting long-operation commands (new generated file).** The feature-agnostic surface
of `LongOperationManager` — everything that needs only an operation id — had no home and was
hand-written per project. `crates/frontend/src/commands/long_operation_commands.rs` is now
generated (modeled on `undo_redo_commands.rs`) and listed in `commands.rs`, exposing
`cancel_operation`, `get_operation_status` / `_progress` / `_result`, `is_operation_finished`,
`list_operations`, `get_operations_summary` and `cleanup_finished_operations`.

**Rolled-back transactions no longer leak their savepoint.** `rollback()` and the `Drop` safety
net now `discard_savepoint` after restoring, instead of holding a whole-store snapshot alive
for the process's lifetime.

### Behavioral changes

- **A latent double-writer bug now fails loudly.** This is the one to plan for. If your app
  ever opened two write transactions on one store concurrently, it previously "worked" while
  silently corrupting data on rollback; it now **panics in debug builds and returns an error in
  release builds**. The message names both parties — the holding thread and call site, and the
  refused one — and distinguishes a genuine second writer from a same-thread re-entrant or
  retried `begin_transaction`. Treat a new panic here as the guard reporting a real
  pre-existing bug, not as a regression introduced by upgrading.
- **Unrelated stores never contend.** The guard is keyed per store, not process-wide, so tests
  that build a fresh `DbContext` per `#[test]` and run concurrently under `cargo test` do not
  trip each other. No test-only carve-out is needed.
- **Long-operation waits cost nothing.** Replacing a 50 ms polling loop removes the per-call
  sleep floor entirely — a loop over 40 trivial operations that spent ~4 s sleeping now returns
  as fast as the work itself.
- **A panicking long operation is now observable.** It settles as `Failed` and emits its event;
  previously it was left `Running` and any waiter or poller hung indefinitely.
- **Frozen reads are opt-in.** Nothing generated calls `begin_frozen_read_transaction` — the
  default read path still reads the live store. It is a tool for you to wire into a
  long-operation read unit of work, not a change to existing behaviour.
- **Frozen reads are atomic w.r.t. themselves, not w.r.t. a writer's multi-step cascade.** A
  write transaction is not one critical section, so a cascading delete/create can leave a brief
  window into which `freeze` can land and capture a cross-table-torn snapshot. This shrinks the
  torn-read window from the whole read to a single instant; it does not eliminate it. See the
  `freeze()` doc comment for the deadlock invariant it relies on.

### How to upgrade

1. **Regenerate affected files**: `database.rs` and the new `database/write_guard.rs`,
   `hashmap_store.rs`, `transactions.rs`, `long_operation.rs`, every entity unit-of-work file
   (`*_units_of_work.rs`), every feature use-case unit-of-work file (`*_uow.rs`), and
   `frontend/src/commands/commands.rs` plus the new
   `frontend/src/commands/long_operation_commands.rs`.
2. **Delete hand-written long-operation commands**: if you wrote your own `cancel_operation`,
   `get_operation_status`, `list_operations` and friends, remove them in favour of the
   generated `long_operation_commands` module, or you will have two copies to keep in sync.
3. **Replace polling loops with the completion signal.** Take the handle, release the manager
   lock, *then* block — waiting while holding that lock stalls every other operation query for
   the operation's whole duration:

   ```rust,ignore
   let completion = ctx.long_operation_manager.lock().unwrap().completion_signal();
   // manager lock released here
   completion.wait_for(&op_id, Some(Duration::from_secs(30)));
   let result = ctx.long_operation_manager.lock().unwrap().get_operation_result(&op_id);
   ```

   `wait_for_operation` on the manager is a convenience for an owner holding it directly — do
   not call it through a shared lock.
4. **Hand-written units of work** (rare): if you implemented `CommandUnitOfWork` yourself
   rather than using the generated one, add the guard by hand — acquire it as the first
   statement of `begin_transaction` and clear the field in both `commit` and `rollback`, *after*
   the transaction's own `commit()`/`rollback()` call. Releasing it before the transaction
   finishes reopens the exact window the guard exists to close.
5. **If a regenerated app starts panicking in `begin_transaction`**, read the message rather
   than removing the guard: it names the call site that still holds the store's slot. The usual
   causes are a second `DbContext`-sharing writer running concurrently, or a unit of work that
   retried `begin_transaction` without a `commit`/`rollback` in between.

---

## v1.7.8 to v1.8.0 — Scoped undo restore (cross-trunk isolation)

**Qleany version**: v1.8.0

### What changed

Undo/redo `snapshot`/`restore` are now **scoped to the subtree they target** instead of
operating on the whole store. The v1.7.0 switch to `im::HashMap` made snapshot *capture* O(1)
by cloning the entire store, but `restore` then *replaced* the entire store — so undoing an
operation on one undoable trunk reverted every other trunk and all non-undoable data (the
savepoint behaviour the snapshot system was meant to replace). This release fixes that while
keeping the O(1) capture.

- `snapshot(ids)` still clones the whole store (O(1), `im` structural sharing) but now also
  records `root_ids`. `EntityTreeSnapshot` gains a `pub root_ids: Vec<EntityId>` field.
- `restore` walks the subtree rooted at `root_ids` (strong relationships only), in both the
  snapshot and the live store, and reconciles **only that subtree**: in-scope rows and the
  forward junctions they own are restored wholesale; the subtree's placement in *external*
  owners/referrers is reconciled surgically (membership only, preserving sibling edits made on
  other undo stacks); entities created after the snapshot are deleted. New generated methods:
  `Repository::restore_subtree` and per-backward-relationship `reconcile_backref_*`.
  `HashMapStoreSnapshot`'s table/junction fields are now `pub(crate)`.
- `UndoableCreateUseCase` no longer wholesale-resets the owner relationship on undo/redo (it
  relied on `set_relationships_in_owner`, which clobbered concurrent siblings); it now leans on
  the already-surgical `remove_multi` plus the scoped `restore`.
- `UndoableSetRelationshipUseCase` / `UndoableMoveRelationshipUseCase` no longer take a
  whole-store savepoint. They capture the affected junction row's prior value and restore just
  that row (a surgical inverse). `WriteRelUoW<RF>` gains a `get_relationship` method to read the
  pre-image.

### Behavioral changes

- **Cross-trunk isolation**: undoing an operation on one undoable trunk no longer reverts other
  trunks or non-undoable data (settings, caches, etc.). This is the headline fix.
- **Precise restore events**: restore now emits `Created`/`Updated`/`Removed` for exactly the
  affected ids (three-way diff of snapshot vs live), instead of a `Created` event for *every*
  entity in the store. Set/move-relationship undo emits a scoped `Updated` for the touched row
  instead of a whole-store `AllEvent::Reset`. UIs that relied on the old "everything changed"
  storm to force a full refresh may need to listen to the precise events.
- **Performance**: capture stays O(1); restore is now O(subtree) plus an O(n) scan per weak
  *backward* relationship (only when one exists), instead of an O(store) replace.
- **Unchanged**: snapshots remain in-memory only (`store_snapshot` is still `#[serde(skip)]`);
  id counters are still preserved across restore.

### How to upgrade

1. **Regenerate affected files**: `snapshot.rs`, `hashmap_store.rs`, entity repository files
   (`*_repository.rs`), entity unit-of-work files (`*_units_of_work.rs`), the use-case traits
   file, and the generated `create.rs`, `set_relationship.rs`, `move_relationship.rs` use cases.
2. **Custom feature use cases**: no API change. Code following the documented pattern
   (`self.snap = uow.snapshot(ids); … uow.restore(&snap)` on undo) becomes scoped automatically
   as long as it passes the correct `ids` — undo no longer reverts unrelated data.
3. **Hand-written `WriteRelUoW` implementations** (rare): add the new `get_relationship` method
   (delegate to the entity repository's `get_relationship`).
4. **If you relied on undo reverting the whole store** (the old behaviour): that no longer
   happens. For an explicit whole-database rollback, use `create_savepoint` /
   `restore_to_savepoint` (or `restore_store`) directly — do not route it through undo.

---

## v1.7.3 to v1.7.4 — Event-hub shutdown via channel wakeup

**Qleany version**: v1.7.4

### What changed

`AppContext::quit_signal: Arc<AtomicBool>` is removed. Background event-hub threads (`EventHub::start_event_loop`, `EventHubClient::start`, mobile bridge `start_event_dispatch`) no longer poll a flag every 100–500 ms. They now block on a `flume::Selector` that waits on either the event channel or a shutdown receiver, so idle wake-ups drop to 0 instead of 5–10 per thread per second.

`AppContext` gains two new fields:

- `pub shutdown_rx: Receiver<()>` — handed to every spawned event-loop thread.
- `shutdown_tx: Arc<Mutex<Option<Sender<()>>>>` (private) — the only live `Sender` clone. `AppContext::shutdown()` `.take()`s it, which makes every cloned receiver see `Disconnected` within microseconds.

`EventHub::start_event_loop`, `EventHubClient::start`, and `start_event_dispatch` now take `Receiver<()>` instead of `Arc<AtomicBool>`.

### Behavioral changes

- **Idle CPU**: ~0 wake-ups per event-loop thread (previously 5/s for `EventHubClient`, 10/s for `EventHub::start_event_loop`, 2/s for the mobile dispatcher). On a host app with many widgets each owning their own backend, savings scale linearly.
- **Shutdown latency**: microseconds (was up to one polling interval).
- **`AppContext::shutdown()` is still `&self` and idempotent** — second call is a no-op because the sender has already been taken.

### How to upgrade

1. Regenerate the affected files: `crates/common/src/event.rs`, `crates/frontend/src/app_context.rs`, `crates/frontend/src/event_hub_client.rs`, `crates/slint_ui/src/main.rs` (if using Slint), and the mobile bridge `events.rs` / `backend.rs` (if using the mobile bridge).
2. **Update hand-written callers**: any code calling `event_hub_client.start(ctx.quit_signal.clone())` must become `event_hub_client.start(ctx.shutdown_rx.clone())`. Same for `start_event_loop` and `start_event_dispatch`.
3. **Hand-written code that read `ctx.quit_signal` directly** (e.g. to coordinate other shutdown work) must switch to a different mechanism — the field no longer exists. The shutdown channel is single-purpose; if you need a broader shutdown bus, either subscribe to `shutdown_rx` from your own thread (you'll see `Disconnected` when shutdown fires) or layer your own signal alongside.

---

## v1.6.3 to v1.7.0 — redb replaced by in-memory HashMap store

**Qleany version**: v1.7.0

### What changed

The Rust storage backend has been replaced. The `redb` embedded database and `postcard` serialization are gone. The new backend is an in-memory store using `im::HashMap` (persistent data structure with structural sharing), giving O(1) snapshots for undo/redo.

### Behavioral changes

- **Rollback-safe transactions**: Write transactions now automatically create a savepoint on `begin_transaction()`. If the transaction is dropped without `commit()` (e.g., on error), `Drop` restores the savepoint — undoing all partial mutations. Previously with redb, this was handled by redb's own transaction abort on drop.
- **Faster snapshots**: Undo/redo snapshots are O(1) instead of O(n) deep clones, thanks to `im::HashMap` structural sharing.
- **No serialization**: Entities are stored as plain Rust types. No postcard encoding/decoding overhead.

### How to upgrade

1. **Regenerate affected files**: Use the Qleany UI or CLI to regenerate the storage-related files: `Cargo.toml` (common crate), `database.rs`, `db_context.rs`, `hashmap_store.rs`, `transactions.rs`, `snapshot.rs`, `error.rs`, `repository_factory.rs`, `setup.rs`, entity table files (`*_table.rs`), entity repository files (`*_repository.rs`), and test files (`transaction_tests.rs`). The old `redb_tests.rs` and `snapshot_tests.rs` can be deleted — their tests have been merged into `transaction_tests.rs`.
2. **Update your workspace `Cargo.toml`**: Remove `redb` and `postcard` from `[workspace.dependencies]` if present. The `im` crate is added automatically by the generated common `Cargo.toml`.
3. **Custom feature use cases**: No changes needed — the UoW trait interface (`begin_transaction`, `commit`, `rollback`, `create_savepoint`, `restore_to_savepoint`) is unchanged. Your use case code works as before, now with automatic rollback on error.

---

## v1.6.0 to v1.6.1 — Crate renaming and publishing metadata

**Qleany version**: v1.6.1

### What changed

No manifest schema changes. These are generated `Cargo.toml` and template improvements.

### Workspace publishing metadata

Generated `Cargo.toml` files now include workspace-level metadata and enable publishing:

```toml
# Before (v1.6.0)
[package]
name = "my-app-common"
version.workspace = true
publish = false

# After (v1.6.1)
[package]
name = "my-app-common"
description = "Shared infrastructure for My App"
authors.workspace = true
documentation.workspace = true
keywords.workspace = true
categories.workspace = true
version.workspace = true
readme = "../../README.md"
publish = true
```

The workspace root `Cargo.toml` now requires a `[workspace.package]` section with shared metadata (authors, documentation, keywords, categories). Generated crates inherit from it.

### Prompt templates

Prompt templates have been slimmed down — they now point to source files for DTOs and entities instead of inlining full definitions.

### How to upgrade

1. Regenerate all `Cargo.toml` files (infrastructure and feature crates) to pick up the new metadata fields.
2. If publishing to crates.io, ensure your workspace root has a `[workspace.package]` section with proper metadata (homepage, repository, license, etc.).
3. No code changes required — this is purely a packaging/metadata update.

---

## v1.5.3 to v1.6.0 — Event publishing moves to UoW layer

**Qleany version**: v1.5.4 through v1.6.0

### What changed

No manifest schema changes. The major change is that event publishing responsibility has moved from controllers into the Unit of Work layer. All UoW factories now receive `event_hub`, and each use case publishes its own event after commit.

### Event publishing (v1.6.0)

- **UoW factory constructor**: Both read-only and read-write use cases now take `(db_context, event_hub)`. Previously, read-only use cases took only `(db_context)`.

  ```rust
  // Before (v1.5.3) — read-only use cases
  let uow_context = MyUseCaseUnitOfWorkFactory::new(db_context);

  // After (v1.6.0) — all use cases
  let uow_context = MyUseCaseUnitOfWorkFactory::new(db_context, event_hub);
  ```

- **UoW trait**: All feature use case traits now require a `publish_*_event` method:

  ```rust
  pub trait MyUseCaseUnitOfWorkTrait: QueryUnitOfWork + Send + Sync {
      fn publish_my_use_case_event(&self, ids: Vec<EntityId>, data: Option<String>);
  }
  ```

- **Event publishing in use cases**: The use case now calls `uow.publish_*_event()` after commit/end_transaction, instead of the controller calling `event_hub.send_event()` directly:

  ```rust
  // In execute():
  uow.commit()?; // or uow.end_transaction()? for read-only
  uow.publish_my_use_case_event(vec![], None);
  ```

- **Controllers simplified**: Controllers no longer contain event-sending code. The `event_hub.send_event(Event { origin, ids, data })` block has been removed from controller templates.

- **UoW structs**: All UoW structs (including read-only) now carry `event_hub: Arc<EventHub>`.

### Float type support (v1.5.6)

- Generated entities and DTOs now exclude `Eq` from derive traits when float fields are present. This is automatic on regeneration.

### Entity test improvements (v1.5.5)

- Generated entity controller tests now include ownership chain validation. No API changes.

### How to upgrade

1. **Regenerate infrastructure files** (nature: Infra) to pick up the new controller and UoW templates.
2. If you have **custom feature use cases**, update:
   - Change `UnitOfWorkFactory::new(db_context)` to `UnitOfWorkFactory::new(db_context, event_hub)` for read-only use cases.
   - Add the `publish_{use_case}_event` method to your UoW trait and implementation:

     ```rust
     // In the trait:
     fn publish_my_use_case_event(&self, ids: Vec<EntityId>, data: Option<String>);

     // In the implementation:
     fn publish_my_use_case_event(&self, ids: Vec<EntityId>, data: Option<String>) {
         self.event_hub.send_event(Event {
             origin: Origin::MyFeature(MyUseCase),
             ids,
             data,
         });
     }
     ```

   - Move event publishing from your controller into the use case's `execute()` method.
   - Add `event_hub: Arc<EventHub>` to your UoW struct and accept it in the factory constructor.

---

## v1.5.0 to v1.5.3 — Error handling and robustness improvements

**Qleany version**: v1.5.1 through v1.5.3

### What changed

No manifest schema changes. These are generated code improvements that affect regenerated projects.

### Error handling (v1.5.1–v1.5.2)

- **Transactions**: `get_read_transaction()` and `get_write_transaction()` now return `Result` instead of panicking on wrong transaction type or consumed state. `commit()`, `rollback()`, `create_savepoint()`, and `restore_to_savepoint()` return descriptive errors instead of panicking on double-commit or missing `begin_transaction()`.
- **Repository factory**: Factory functions return `Result`, so all unit of work call sites must use `?` to propagate errors. If you have custom UoW implementations, update repository creation calls from `repository_factory::write::create_*_repository(transaction)` to `repository_factory::write::create_*_repository(transaction)?`.
- **Undo/redo**: `begin_composite()` now returns `Result<()>` instead of panicking on mismatched stack IDs. `cancel_composite()` now undoes any already-executed sub-commands before clearing state. Failed `undo()` and `redo()` operations re-push the command to its original stack instead of dropping it.
- **Table constraints**: One-to-one constraint violations return `RepositoryError::ConstraintViolation` instead of panicking.
- **New error variants**: `RepositoryError` gains `ConstraintViolation(String)` and `Other(anyhow::Error)`.
- **Proc macros**: `#[macros::uow_action]` with missing arguments now emits a compile error instead of panicking.
- **DTO enums**: Enum imports in generated DTO files are now `pub use` instead of `use`, making them accessible to external crates.

### Event loop and long operations (v1.5.3)

- **Event loop**: `start_event_loop` now returns `thread::JoinHandle<()>` and uses `recv_timeout(100ms)` so the stop signal is checked even when no events arrive. This fixes unresponsive shutdown. (Superseded in v1.7.4 — the `recv_timeout` poll is gone, replaced by a true blocking `flume::Selector` wakeup. See the v1.7.3 → v1.7.4 entry.)
- **Long operations**: A `lock_or_recover` helper handles mutex poisoning gracefully in `LongOperationManager` and `OperationHandle`, replacing all `.lock().unwrap()` calls.

### Mobile bridge (v1.5.1)

- **Feature method naming**: Feature use case methods now include the feature prefix (e.g., `handling_manifest_save()` instead of `save()`). Swift/Kotlin async wrappers follow suit (`handlingManifestSaveAsync()`).
- **Cross-module types**: A `mobile_types` module re-exports entity types across command modules.
- **Entity conversions**: `From<Entity> for MobileEntityDto` and reverse conversions are now generated.

### How to upgrade

1. Regenerate your project's infrastructure files (nature: Infra) to pick up the new error handling patterns.
2. If you have **custom UoW implementations** (feature use cases), update:
   - Replace `.take().unwrap()` on transaction `Option`s with `.take().ok_or_else(|| anyhow!("No active transaction"))?`
   - Add `?` after `repository_factory::write::create_*_repository(...)` and `repository_factory::read::create_*_repository(...)` calls
   - Update `begin_composite()` call sites to handle the new `Result<()>` return type
3. If you use the **mobile bridge**, update Swift/Kotlin call sites to use the new feature-prefixed method names.

### Cargo workspace dependencies

Generated `Cargo.toml` templates now use workspace-level dependency declarations. Regenerate your Cargo files to pick up this change.

---

## Schema v4 to v5 — `is_list` for entity fields

**Qleany version**: v1.4.0

### What changed

Entity fields now support `is_list: true`, the same way DTO fields already did. This allows declaring list/array fields of primitive types (string, integer, uinteger, float, boolean, uuid, datetime) directly on entities.

### Constraints

- `is_list` cannot be used with `entity` or `enum` field types.
- `is_list` and `optional` are mutually exclusive on the same field.

### Example

```yaml
entities:
  - name: Project
    inherits_from: EntityBase
    fields:
      - name: title
        type: string
      - name: labels
        type: string
        is_list: true
      - name: scores
        type: float
        is_list: true
```

### Automatic migration

Qleany auto-migrates v2+ manifests on load. When you open a v4 manifest, the migrator bumps the version to 5 before validation. No manual editing is required.

### Manual migration

Change the schema version:

```yaml
schema:
  version: 5    # was 4
```

No other manifest changes are needed — `is_list` defaults to `false` when omitted.

### Storage

- **Rust**: list fields are stored as `Vec<T>` in the entity struct, held as plain Rust types in the in-memory HashMap store.
- **C++/Qt**: list fields are stored as `QList<T>` in the entity struct, serialized as JSON arrays in SQLite TEXT columns.

---

## Schema v3 to v4

**Qleany version**: v1.0.31

### What changed

The `validator` use case property has been removed.

### Reasons for the change

Validation is the responsibility of the developer.

### Automatic migration

Qleany auto-migrates v2+ manifests on load. When you open a v3 manifest, the migrator strips all `validator` fields and bumps the version to 4 before validation. No manual editing is required to load an old manifest.

If you save the manifest afterwards (from the UI), the file is written as v4.

From the CLI, it's the same: if you run `qleany generate` on a v3 manifest, it will be auto-migrated to v4 before generation. To only migrate the manifest, use `qleany upgrade` instead.


### Manual migration

If you prefer to update the file yourself:

1. Change the schema version:

```yaml
schema:
  version: 4    # was 3
```

2. Remove every `validator:` line from your entities:

```diff
 feature:
   - name : my_feature
     use_cases:
       - name: my_use_case
-        validator: true
```

No other manifest changes are needed.

### Behavioral differences

None

### Code generation templates

Never used.

---

## Schema v2 to v3

**Qleany version**: v1.0.29

### What changed

The `allow_direct_access` entity property has been removed. Every entity that isn't heritage-only now always gets its `direct_access/` files generated.

### Reasons for the change

The direct_access/ is an internal API. `allow_direct_access: true` skipped generation of the files for an entity. Yet, this entity could have needed to offer a list_model or a single model, which wouldnt be possible without direct_access/ files.
So, from now on, all non-heritage entities always get their `direct_access/` files generated. At compilation time, unused C++ functions (static libraries) are stripped from the binary. Same for Rust. In shared C++ libraries, C++ unused functions are compiled, yet the overweight is negligible.

### Automatic migration

Qleany auto-migrates v2+ manifests on load. When you open a v2 manifest, the migrator strips all `allow_direct_access` fields and bumps the version to 3 before validation. No manual editing is required to load an old manifest.

If you save the manifest afterwards (from the UI), the file is written as v3.

From the CLI, it's the same: if you run `qleany generate` on a v2 manifest, it will be auto-migrated to v3 before generation. To only migrate the manifest, use `qleany upgrade` instead.

### Manual migration

If you prefer to update the file yourself:

1. Change the schema version:

```yaml
schema:
  version: 3    # was 2
```

2. Remove every `allow_direct_access:` line from your entities:

```diff
 entities:
   - name: EntityBase
     only_for_heritage: true
-    allow_direct_access: false
     fields:
       ...

   - name: Car
     inherits_from: EntityBase
-    allow_direct_access: true
     fields:
       ...
```

That's it. No other manifest changes are needed.

### Behavioral differences

| Before (v2) | After (v3) |
|---|---|
| `allow_direct_access: false` hid an entity from `direct_access/` generation | Use `only_for_heritage: true` instead (which also skips generation) |
| `allow_direct_access: true` (the default) generated files | All non-heritage entities always generate files |

If you had entities with `allow_direct_access: false` that were **not** `only_for_heritage: true`, those entities will now generate `direct_access/` files. If you don't want that, mark them `only_for_heritage: true`.

### Code generation templates

Tera templates that referenced `ent.inner.allow_direct_access` now use `not ent.inner.only_for_heritage`. If you've written custom templates that check this field, update them accordingly.
