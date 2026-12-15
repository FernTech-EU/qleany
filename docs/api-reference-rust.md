# API Reference - Rust

This document is the API reference for Qleany-generated Rust code. It covers the APIs you interact with as a developer: **Entity Controllers**, **Feature Controllers**, and the **Unit of Work proc macros** you adapt when implementing custom use cases.

For general architecture and code structure, see [Generated Code - Rust](generated-code-rust.md).

---

## Entity Controller

**File:** `crates/direct_access/src/{entity}/{entity}_controller.rs`

Entity controllers are free functions (not methods on a struct) that provide CRUD and relationship operations on a single entity type. All operations are **synchronous** and return `anyhow::Result<T>`.

### CRUD Functions

#### create_orphan

```rust
pub fn create_orphan(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entity: &CreateCarDto,
) -> Result<CarDto>
```

Creates a single entity without an owner.

#### create_orphan_multi

```rust
pub fn create_orphan_multi(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entities: &[CreateCarDto],
) -> Result<Vec<CarDto>>
```

Batch version of `create_orphan`.

#### create

```rust
// Only available if the entity has an owner (defined in the manifest)
pub fn create(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entity: &CreateCarDto,
    owner_id: EntityId,
    index: i32,              // insertion position; -1 = append
) -> Result<CarDto>
```

Creates an entity and attaches it to its owner.

#### create_multi

```rust
pub fn create_multi(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entities: &[CreateCarDto],
    owner_id: EntityId,
    index: i32,
) -> Result<Vec<CarDto>>
```

Batch version of `create`.

#### get

```rust
pub fn get(
    db_context: &DbContext,
    id: &EntityId,
) -> Result<Option<CarDto>>
```

Fetches a single entity by ID. Returns `None` if not found.

#### get_multi

```rust
pub fn get_multi(
    db_context: &DbContext,
    ids: &[EntityId],
) -> Result<Vec<Option<CarDto>>>
```

Fetches multiple entities. Each entry is `None` if the corresponding ID was not found.

#### get_all

```rust
pub fn get_all(
    db_context: &DbContext,
) -> Result<Vec<CarDto>>
```

Returns all entities of this type. Use with caution on large tables.

#### update

```rust
pub fn update(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entity: &UpdateCarDto,
) -> Result<CarDto>
```

Updates scalar fields only (no relationship changes). Accepts `UpdateCarDto` which contains `id` + scalar fields. Convert from `CarDto` via `.into()`:

```rust
let dto: CarDto = car_controller::get(&db, &id)?.unwrap();
let update_dto: UpdateCarDto = dto.into(); // drops relationship fields
```

#### update_multi

```rust
pub fn update_multi(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entities: &[UpdateCarDto],
) -> Result<Vec<CarDto>>
```

Batch version of `update`.

#### update_with_relationships

```rust
pub fn update_with_relationships(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entity: &CarDto,
) -> Result<CarDto>
```

Updates both scalar fields and relationship (junction table) data. Accepts the full `CarDto`. Use when you need to change relationship fields alongside scalar fields. Every target of every relationship field must exist, as for `set_relationship` (a required to-one field that holds 0 has none yet and is not checked); otherwise the call returns `MissingRelationshipTarget` and writes nothing. Its undo and its redo check the same, and fail while a target they would write back is gone.

The event it emits says what changed. If a scalar field changed (or nothing did), it is one `CarUpdated` without `data`. If only relationships changed, it is one `CarUpdated` per changed relationship with `"<Field>:<ids>"` in `data`, the form `set_relationship` uses.

#### update_with_relationships_multi

```rust
pub fn update_with_relationships_multi(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    entities: &[CarDto],
) -> Result<Vec<CarDto>>
```

Batch version of `update_with_relationships`. The call sends at most one `CarUpdated` without `data`, for all the entities announced that way, and one per relationship field, for all the entities of which only relationships changed and that field among them. Such an event lists those entities in `ids` and carries one list per entity in `data`, in the same order, separated by semicolons: `"Wheels:4,7;;4"` gives the first entity wheels 4 and 7, the second none and the third wheel 4. `common::event::relationship_update_data` builds that text. With a single entity it is the `"<Field>:<ids>"` of `set_relationship`.

#### remove

```rust
pub fn remove(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    id: &EntityId,
) -> Result<()>
```

Deletes a single entity. Strong (owned) children are cascade-deleted.

Every other entity that pointed at a removed one loses it from its relationship, and is told: next to the `CarRemoved` and the owner's `Updated`, each relationship that held a removed entity gets one `Updated` of the referring entity, with the referring rows in `ids` and what each has left in `data`, in the form `update_with_relationships_multi` uses. The redo of a removal sends the same events, and its undo an `Updated` per referring row with the ids it has again.

Undoing a removal puts the entity back where it was: in its owner's list, and in the relationships that pointed at it. A to-one field (`one_to_one`, `many_to_one`) holds one id, so a referrer that was given another target since the removal keeps it. For the same reason an entity that comes back does not take a `one_to_one`, `one_to_many` or `ordered_one_to_many` target that another entity holds now (a target of those belongs to one entity). When the place of a strong `one_to_one` child is taken by another child, the undo fails with a `ConstraintViolation`, changes nothing, and stays on the stack: it works once the place is free.

A restore writes only what an ordinary write could, and announces only what it changed. A target removed since the removal is left out of the restored row; a referrer removed since gets nothing; a child of an ordered list comes back after the nearest item that preceded it and is still there. When the owner of the removed entity no longer exists, the undo fails like the taken place above, and works again if the owner comes back. The redo of a `create` restores the created rows by the same rule and can fail the same way. An entry that fails stays at the head of its stack and fails again until its cause is gone; `clear_stack` gives the history up.

#### remove_multi

```rust
pub fn remove_multi(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    ids: &[EntityId],
) -> Result<()>
```

Batch version of `remove`.

### Relationship Functions

Only available if the entity has forward relationships defined in the manifest.

#### get_relationship

```rust
pub fn get_relationship(
    db_context: &DbContext,
    id: &EntityId,
    field: &CarRelationshipField,
) -> Result<Vec<EntityId>>
```

Returns the IDs of related entities for a given relationship field.

#### get_relationship_many

```rust
pub fn get_relationship_many(
    db_context: &DbContext,
    ids: &[EntityId],
    field: &CarRelationshipField,
) -> Result<HashMap<EntityId, Vec<EntityId>>>
```

Batch version of `get_relationship`. Returns a map from each entity ID to its related IDs.

#### get_relationship_count

```rust
pub fn get_relationship_count(
    db_context: &DbContext,
    id: &EntityId,
    field: &CarRelationshipField,
) -> Result<usize>
```

Returns the number of related entities without loading them.

#### get_relationship_in_range

```rust
pub fn get_relationship_in_range(
    db_context: &DbContext,
    id: &EntityId,
    field: &CarRelationshipField,
    offset: usize,
    limit: usize,
) -> Result<Vec<EntityId>>
```

Returns a paginated slice of related entity IDs, starting at `offset` and returning at most `limit` entries.

#### set_relationship

```rust
pub fn set_relationship(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    dto: &CarRelationshipDto,
) -> Result<()>
```

Replaces the relationship. The `CarRelationshipDto` contains the entity ID, the relationship field, and the new list of related IDs. The source and targets must exist and target IDs must be distinct. One-to-many targets cannot already belong to another source in the same relationship, even when the relationship is weak. Many-to-many permits sharing. Invalid writes return an error without changing the relationship. The repository-level `set_relationship_multi` validates the whole replacement batch before applying it, allowing atomic transfers between sources.

A write of the list the row already holds is checked and announced like any other, but leaves no entry on the undo stack: an undo of it would write that list back over a later write. The same goes for `update`, `update_multi`, `update_with_relationships` and `update_with_relationships_multi` that leave every row as it was; one that changes some rows records those alone. Rows are compared with `SameValues`, so a rewritten NaN is no change and a sign flip of a zero is one. A call that records nothing leaves `last_pushed_seq()` at `None`.

#### move_relationship

```rust
pub fn move_relationship(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    // only if entity is undoable:
    undo_redo_manager: &mut UndoRedoManager,
    stack_id: Option<u64>,
    id: &EntityId,
    field: &CarRelationshipField,
    ids_to_move: &[EntityId],
    new_index: i32,
) -> Result<Vec<EntityId>>
```

Reorders specific related IDs within an ordered relationship. Takes the entity ID, the relationship field, the IDs to move, and the new index (`-1` means append at end). Returns the reordered list of related IDs. Only `ordered_one_to_many` is supported. Every moved ID must already belong to this source and occur only once in the request; missing IDs and other relationship types return an error without mutation. Use `set_relationship` to attach or detach targets.

The undo and the redo of a move reorder the list as they find it, and only the items the move found in it, among the places those items fill. The undo puts them back in the order the move found them; the redo puts them back in the order the undo found them, which is the order the move produced unless they were reordered since. A target attached since, on another stack or on none, stays in the list at its place, and one detached since is not brought back. An undo followed at once by a redo, or a redo followed at once by an undo, gives back the list it started from.

A move that leaves the list as it was (the items are already there) sends no event and leaves no entry on the undo stack.

### Usage Examples

```rust
use direct_access::car::controller;
use direct_access::car::dtos::{CreateCarDto, CarDto};
use common::types::EntityId;

// Read-only operations (no event_hub needed)
let car = controller::get(&db_context, &EntityId::new(1))?;
let all_cars = controller::get_all(&db_context)?;
let some_cars = controller::get_multi(&db_context, &[EntityId::new(1), EntityId::new(2)])?;

// Write operations (need event_hub for event emission)
let created = controller::create_orphan(&db_context, &event_hub, &create_dto)?;
let updated = controller::update(&db_context, &event_hub, &car_dto)?;
controller::remove(&db_context, &event_hub, &EntityId::new(1))?;

// Undoable write operations (need undo_redo_manager)
let created = controller::create_orphan(
    &db_context, &event_hub, &mut undo_redo_manager, Some(stack_id), &create_dto,
)?;

// Relationships
let passenger_ids = controller::get_relationship(
    &db_context, &EntityId::new(1), &CarRelationshipField::Passengers,
)?;
let many = controller::get_relationship_many(
    &db_context, &[EntityId::new(1), EntityId::new(2)], &CarRelationshipField::Passengers,
)?;
let count = controller::get_relationship_count(
    &db_context, &EntityId::new(1), &CarRelationshipField::Passengers,
)?;
let page = controller::get_relationship_in_range(
    &db_context, &EntityId::new(1), &CarRelationshipField::Passengers, 0, 10,
)?;
controller::set_relationship(
    &db_context, &event_hub, &relationship_dto,
)?;
let reordered = controller::move_relationship(
    &db_context, &event_hub, &EntityId::new(1),
    &CarRelationshipField::Passengers, &[EntityId::new(3), EntityId::new(5)], -1,
)?;
```

---

## Feature Controller

**File:** `crates/{feature}/src/{feature}_controller.rs`

Feature controllers are free functions for custom use cases grouped by feature. The controller is generated; **you implement the use case logic**.

### Generated Functions

The DTOs of a feature derive `PartialEq`, and `Eq` unless they hold a float: an `f64` field, or an enum that reaches one, directly or through the entity enums, entities and feature DTO enums its variants name (`Marked(TaskMark)` where `TaskMark::Wrap(TaskScore)` and `TaskScore::Score(f64)`).

For each use case defined in the manifest, the controller generates a function. The shape depends on the use case configuration:

#### Standard use case (with input DTO, with output DTO)

```rust
pub fn save(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    dto: &SaveDto,
) -> Result<SaveResultDto>
```

#### Standard use case (no input DTO, no output DTO)

```rust
pub fn initialize(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
) -> Result<()>
```

#### Long operation use case

Long operations run on a background thread with progress tracking:

```rust
// Start the operation, returns an operation ID
pub fn generate_code(
    db_context: &DbContext,
    event_hub: &Arc<EventHub>,
    long_operation_manager: &mut LongOperationManager,
    dto: &GenerateCodeDto,
) -> Result<String>

// Poll progress
pub fn get_generate_code_progress(
    long_operation_manager: &LongOperationManager,
    operation_id: &str,
) -> Option<OperationProgress>

// Get result: Ok(None) while running, Ok(Some(dto)) once completed,
// Err once failed or cancelled, or for an unknown id
pub fn get_generate_code_result(
    long_operation_manager: &LongOperationManager,
    operation_id: &str,
) -> Result<Option<GenerateCodeResultDto>>
```

### Event Emission

After a successful use case execution, the use case emits a feature event via the UoW's `publish_*_event()` method. This is called from within the use case, after the transaction commits:

```rust
// In the use case's execute() method, after commit:
uow.publish_save_event(vec![], None);
```

The UoW implementation sends the event directly through the `EventHub`:

```rust
// Generated implementation in the UoW:
fn publish_save_event(&self, ids: Vec<EntityId>, data: Option<String>) {
    self.event_hub.send_event(Event {
        origin: Origin::HandlingManifest(Save),
        ids,
        data,
    });
}
```

The `ids` and `data` parameters let you attach context to the event (e.g., which entity IDs were affected). The generated scaffold passes `vec![]` and `None` by default — adapt these in your use case implementation.

You can subscribe to these events to trigger UI updates or other reactions.

### Usage Examples

```rust
use handling_manifest::controller;

// Standard use case
let result = controller::save(&db_context, &event_hub, &save_dto)?;

// Long operation
let op_id = controller::generate_code(
    &db_context, &event_hub, &mut long_op_manager, &dto,
)?;

// Check progress (e.g., in a loop or callback)
if let Some(progress) = controller::get_generate_code_progress(&long_op_manager, &op_id) {
    println!("{}% - {}", progress.percentage, progress.message.unwrap_or_default());
}

// Poll for the result. `Ok(None)` means "still running" and nothing else.
use common::long_operation::OperationError;

match controller::get_generate_code_result(&long_op_manager, &op_id) {
    Ok(Some(result)) => println!("Generated {} files", result.file_count),
    Ok(None) => { /* still running: ask again later */ }
    Err(err) => match err.downcast_ref::<OperationError>() {
        Some(OperationError::Failed { reason, detail }) => eprintln!("failed: {reason} ({detail})"),
        Some(OperationError::Cancelled) => eprintln!("cancelled"),
        Some(OperationError::NotFound(id)) => eprintln!("no operation {id}"),
        Some(OperationError::Forgotten(id)) => eprintln!("{id} ended too long ago"),
        None => eprintln!("the result could not be read: {err:#}"),
    },
}
```

To wait without polling, block on `long_op_manager.completion_signal()` (taken
before releasing any lock on the manager) and read the result once it returns.

---

## Custom Unit of Work (Proc Macros)

**Files you edit:**

- Use case + trait: `crates/{feature}/src/use_cases/{use_case}_uc.rs`
- Implementation: `crates/{feature}/src/units_of_work/{use_case}_uow.rs`

When Qleany generates a custom feature use case, it scaffolds a UoW trait and implementation with `TODO` comments. Your job is to **adapt the `#[macros::uow_action]` attributes** to expose only the entity operations your use case needs.

### How It Works

The `#[macros::uow_action]` proc macro decorates the `impl Trait for UoW` block. Each attribute generates a trait method (on the trait) or an implementation (on the impl block). The same set of attributes must appear on **both** the trait definition and the impl block.

The generated UoW implements either `CommandUnitOfWork` (read-write) or `QueryUnitOfWork` (read-only) for transaction management.

### Available Actions

**Read-write actions** (use with `CommandUnitOfWork`):

| Action                         | Generated method signature                                                        |
|--------------------------------|-----------------------------------------------------------------------------------|
| `CreateOrphan`                 | `fn create_orphan_name(&self, entity: &Name) -> Result<Name>`                    |
| `CreateOrphanMulti`            | `fn create_orphan_name_multi(&self, entities: &[Name]) -> Result<Vec<Name>>`     |
| `Create`                       | `fn create_name(&self, entity: &Name, owner_id: EntityId, index: i32) -> Result<Name>` |
| `CreateMulti`                  | `fn create_name_multi(&self, entities: &[Name], owner_id: EntityId, index: i32) -> Result<Vec<Name>>` |
| `Get`                          | `fn get_name(&self, id: &EntityId) -> Result<Option<Name>>`                      |
| `GetMulti`                     | `fn get_name_multi(&self, ids: &[EntityId]) -> Result<Vec<Option<Name>>>`        |
| `GetAll`                       | `fn get_all_name(&self) -> Result<Vec<Name>>`                                    |
| `Update`                       | `fn update_name(&self, entity: &Name) -> Result<Name>`                           |
| `UpdateMulti`                  | `fn update_name_multi(&self, entities: &[Name]) -> Result<Vec<Name>>`            |
| `UpdateWithRelationships`      | `fn update_name_with_relationships(&self, entity: &Name) -> Result<Name>`                           |
| `UpdateWithRelationshipsMulti` | `fn update_name_with_relationships_multi(&self, entities: &[Name]) -> Result<Vec<Name>>`            |
| `Remove`                       | `fn remove_name(&self, id: &EntityId) -> Result<()>`                             |
| `RemoveMulti`                  | `fn remove_name_multi(&self, ids: &[EntityId]) -> Result<()>`                    |
| `GetRelationship`              | `fn get_name_relationship(&self, id: &EntityId, field: &RF) -> Result<Vec<EntityId>>` |
| `GetRelationshipsFromRightIds` | `fn get_name_relationships_from_right_ids(&self, field: &RF, right_ids: &[EntityId]) -> Result<Vec<(EntityId, Vec<EntityId>)>>` |
| `SetRelationship`              | `fn set_name_relationship(&self, id: &EntityId, field: &RF, right_ids: &[EntityId]) -> Result<()>` |
| `SetRelationshipMulti`         | `fn set_name_relationship_multi(&self, field: &RF, relationships: Vec<(EntityId, Vec<EntityId>)>) -> Result<()>` |
| `MoveRelationship`             | `fn move_name_relationship(&self, id: &EntityId, field: &RF, ids_to_move: &[EntityId], new_index: i32) -> Result<Vec<EntityId>>` |
| `Snapshot`                     | `fn snapshot_name(&self, ids: &[EntityId]) -> Result<EntityTreeSnapshot>`        |
| `Restore`                      | `fn restore_name(&self, snap: &EntityTreeSnapshot) -> Result<()>`                |

**Read-only actions** (use with `QueryUnitOfWork`):

| Action                          | Generated method signature                                                        |
|---------------------------------|-----------------------------------------------------------------------------------|
| `GetRO`                         | `fn get_name(&self, id: &EntityId) -> Result<Option<Name>>`                      |
| `GetMultiRO`                    | `fn get_name_multi(&self, ids: &[EntityId]) -> Result<Vec<Option<Name>>>`        |
| `GetAllRO`                      | `fn get_all_name(&self) -> Result<Vec<Name>>`                                    |
| `GetRelationshipRO`             | `fn get_name_relationship(&self, id: &EntityId, field: &RF) -> Result<Vec<EntityId>>` |
| `GetRelationshipsFromRightIdsRO`| `fn get_name_relationships_from_right_ids(&self, field: &RF, right_ids: &[EntityId]) -> Result<Vec<(EntityId, Vec<EntityId>)>>` |

> Do not mix read-only (`*RO`) and write actions in the same unit of work.

These two tables are the complete action set. Any other name is a compile error
(`Unknown action`) pointing at the attribute. In particular, the relationship
`many` / `count` / `in_range` operations have no `uow_action` form: they live on
the entity repositories and are exposed by the generated direct-access entity
controllers, so a feature unit of work that needs one calls the repository
itself.

**For long operations**, add `thread_safe = true` to the **implementation** attributes (not the trait). This makes the generated code use `Mutex` instead of `RefCell` for thread safety.

### Full Example

Given a "Save" use case in the "HandlingManifest" feature that needs to read and update `Work` and `Setting` entities:

**Use case + trait** (`use_cases/save_uc.rs`):

The developer only have to adapt the `#[macros::uow_action]` attributes to expose only the entity operations your use case needs. Then, implement the use case logic.

```rust
use common::database::CommandUnitOfWork;

pub trait SaveUnitOfWorkFactoryTrait {
    fn create(&self) -> Box<dyn SaveUnitOfWorkTrait>;
}

// Adapt these macros to your needs:
#[macros::uow_action(entity = "Work", action = "Get")]
#[macros::uow_action(entity = "Work", action = "Update")]
#[macros::uow_action(entity = "Setting", action = "Get")]
#[macros::uow_action(entity = "Setting", action = "GetMulti")]
pub trait SaveUnitOfWorkTrait: CommandUnitOfWork {
    fn publish_save_event(&self, ids: Vec<EntityId>, data: Option<String>);
}

pub struct SaveUseCase {
    uow_factory: Box<dyn SaveUnitOfWorkFactoryTrait>,
}

impl SaveUseCase {
    pub fn new(uow_factory: Box<dyn SaveUnitOfWorkFactoryTrait>) -> Self {
        SaveUseCase { uow_factory }
    }

    pub fn execute(&mut self, dto: &SaveDto) -> Result<SaveResultDto> {
        let mut uow = self.uow_factory.create();
        uow.begin_transaction()?;

        // Use the UoW methods you declared:
        let work = uow.get_work(&dto.work_id)?
            .ok_or_else(|| anyhow!("Work not found"))?;

        let setting = uow.get_setting(&dto.setting_id)?
            .ok_or_else(|| anyhow!("Setting not found"))?;

        // ... your business logic ...

        let updated_work = uow.update_work(&work)?;

        uow.commit()?;

        // Emit the feature event (adapt ids/data to your needs):
        uow.publish_save_event(vec![], None);

        Ok(SaveResultDto { /* ... */ })
    }
}
```

**Implementation** (`units_of_work/save_uow.rs`):

The developer only have to adapt the `#[macros::uow_action]` attributes to expose only the entity operations your use case needs.

```rust
use crate::use_cases::save_uc::{SaveUnitOfWorkFactoryTrait, SaveUnitOfWorkTrait};
use common::database::CommandUnitOfWork;

pub struct SaveUnitOfWork {
    context: DbContext,
    transaction: Option<Transaction>,
    event_hub: Arc<EventHub>,
    event_buffer: RefCell<EventBuffer>,
}

impl SaveUnitOfWork {
    pub fn new(db_context: &DbContext, event_hub: &Arc<EventHub>) -> Self {
        SaveUnitOfWork {
            context: db_context.clone(),
            transaction: None,
            event_hub: event_hub.clone(),
            event_buffer: RefCell::new(EventBuffer::new()),
        }
    }
}

impl CommandUnitOfWork for SaveUnitOfWork {
    fn begin_transaction(&mut self) -> Result<()> {
        self.transaction = Some(Transaction::begin_write_transaction(&self.context)?);
        self.event_buffer.get_mut().begin_buffering();
        Ok(())
    }

    fn commit(&mut self) -> Result<()> {
        self.transaction
            .take()
            .ok_or_else(|| anyhow!("No active transaction to commit"))?
            .commit()?;
        for event in self.event_buffer.get_mut().flush() {
            self.event_hub.send_event(event);
        }
        Ok(())
    }

    fn rollback(&mut self) -> Result<()> {
        self.transaction
            .take()
            .ok_or_else(|| anyhow!("No active transaction to rollback"))?
            .rollback()?;
        self.event_buffer.get_mut().discard();
        Ok(())
    }

    fn create_savepoint(&self) -> Result<types::Savepoint> {
        self.transaction
            .as_ref()
            .ok_or_else(|| anyhow!("No active transaction for savepoint"))?
            .create_savepoint()
    }

    fn restore_to_savepoint(&mut self, savepoint: types::Savepoint) -> Result<()> {
        let mut transaction = self.transaction
            .take()
            .ok_or_else(|| anyhow!("No active transaction to restore"))?;
        transaction.restore_to_savepoint(savepoint)?;
        self.event_buffer.get_mut().discard();
        self.event_hub.send_event(Event {
            origin: Origin::DirectAccess(DirectAccessEntity::All(AllEvent::Reset)),
            ids: vec![],
            data: None,
        });
        self.transaction = Some(transaction);
        Ok(())
    }
}

// Same macros as the trait, matching exactly:
#[macros::uow_action(entity = "Work", action = "Get")]
#[macros::uow_action(entity = "Work", action = "Update")]
#[macros::uow_action(entity = "Setting", action = "Get")]
#[macros::uow_action(entity = "Setting", action = "GetMulti")]
impl SaveUnitOfWorkTrait for SaveUnitOfWork {
    fn publish_save_event(&self, ids: Vec<EntityId>, data: Option<String>) {
        self.event_hub.send_event(Event {
            origin: Origin::HandlingManifest(Save),
            ids,
            data,
        });
    }
}

pub struct SaveUnitOfWorkFactory {
    context: DbContext,
    event_hub: Arc<EventHub>,
}

impl SaveUnitOfWorkFactory {
    pub fn new(db_context: &DbContext, event_hub: &Arc<EventHub>) -> Self {
        SaveUnitOfWorkFactory {
            context: db_context.clone(),
            event_hub: event_hub.clone(),
        }
    }
}

impl SaveUnitOfWorkFactoryTrait for SaveUnitOfWorkFactory {
    fn create(&self) -> Box<dyn SaveUnitOfWorkTrait> {
        Box::new(SaveUnitOfWork::new(&self.context, &self.event_hub))
    }
}
```

### Transaction Methods

These are available on every UoW via `CommandUnitOfWork` or `QueryUnitOfWork`.

**CommandUnitOfWork** (read-write):

| Method                                      | Purpose                                                            |
|---------------------------------------------|--------------------------------------------------------------------|
| `begin_transaction(&mut self)`              | Start a write transaction and begin event buffering                |
| `commit(&mut self)`                         | Commit; flush buffered events on success                           |
| `rollback(&mut self)`                       | Roll back the transaction and discard buffered events              |
| `create_savepoint(&self)`                   | Create a savepoint within the current transaction                  |
| `restore_to_savepoint(&mut self, sp)`       | Restore to a savepoint, discard events, emit Reset                 |

Do not use savepoint without understanding the implications: please read [Undo-Redo Architecture # savepoints](undo-redo-architecture.md#savepoints)

**QueryUnitOfWork** (read-only):

| Method                        | Purpose                              |
|-------------------------------|--------------------------------------|
| `begin_transaction(&self)`    | Start a read transaction             |
| `end_transaction(&self)`      | End the read transaction             |

The event buffering ensures that if a transaction fails, no events are emitted and the UI stays consistent.

### Undoable Custom Use Cases

If a custom use case is marked `undoable: true` in the manifest, the generated scaffold includes an `UndoRedoCommand` impl:

```rust
impl UndoRedoCommand for SaveUseCase {
    fn undo(&mut self) -> Result<()> {
        // TODO: implement undo logic
        unimplemented!();
    }

    fn redo(&mut self) -> Result<()> {
        // TODO: implement redo logic
        unimplemented!();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
```

You implement the `undo()` and `redo()` methods. The controller will call `undo_redo_manager.add_command_to_stack(Box::new(uc), stack_id)` after a successful `execute()`.
