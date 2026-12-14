# Mobile Bridge Development

Qleany can generate a **mobile bridge** crate that wraps your Rust backend for consumption by iOS (Swift) and Android (Kotlin) apps. The bridge uses [UniFFI](https://mozilla.github.io/uniffi-rs/) to produce a synchronous FFI surface, with platform-native async wrappers generated as Swift and Kotlin source files.

## Enabling Mobile Targets

Add `rust_ios` and/or `rust_android` to your manifest's `ui` section:

```yaml
ui:
  rust_cli: true
  rust_slint: true
  rust_ios: true       # generates mobile_bridge + Swift wrappers
  rust_android: true   # generates mobile_bridge + Kotlin wrappers
```

Either flag triggers generation of the `mobile_bridge` crate. Both flags together generate wrappers for both platforms.

Platform-specific build and integration guides are generated alongside the crate:
- **iOS**: `crates/mobile_bridge/README-iOS.md` (prerequisites, `cargo-swift` workflow, Xcode integration)
- **Android**: `crates/mobile_bridge/README-Android.md` (prerequisites, `cargo-ndk` workflow, Gradle setup, ProGuard rules)

## Generated Structure

```
crates/mobile_bridge/
├── Cargo.toml
├── uniffi.toml                       # UniFFI custom type mappings
├── src/
│   ├── lib.rs                        # Module declarations + re-exports
│   ├── mobile_types.rs               # Cross-module type re-exports
│   ├── backend.rs                    # MobileBackend lifecycle + listeners
│   ├── custom_types.rs               # MobileDateTime
│   ├── errors.rs                     # MobileError enum
│   ├── events.rs                     # MobileEventKind, dispatch, fan-out
│   ├── undo_redo_commands.rs         # Undo/redo wrappers
│   ├── {entity}_commands.rs          # Per-entity CRUD + relationships
│   └── {feature}_commands.rs         # Per-feature use case wrappers
├── tests/
│   └── integration_tests.rs
├── swift/
│   ├── MobileBackend+Async.swift     # Swift async/await wrappers
│   └── MobileBridgeTests.swift       # XCTest suite
├── kotlin/
│   ├── MobileBackendAsync.kt         # Kotlin suspend wrappers
│   └── MobileBridgeTest.kt           # JUnit test suite
├── README-iOS.md                     # iOS build guide
└── README-Android.md                 # Android build guide
```

## Architecture

The mobile bridge sits between platform code and the `frontend` crate:

```
     Swift / Kotlin (async)
              │
     ┌────────┴────────┐
     │  mobile_bridge   │   Synchronous UniFFI surface
     │  (cdylib/static) │
     └────────┬────────┘
              │
     ┌────────┴────────┐
     │    frontend      │   Commands, AppContext, FlatEvent
     └────────┬────────┘
              │
     ┌────────┴────────┐
     │  common, direct_ │   Entities, repos, database
     │  access, features│
     └─────────────────┘
```

**Key design decisions:**

- The Rust core stays fully synchronous. No async runtime.
- Platform-native async (`Task.detached` on iOS, `withContext(Dispatchers.IO)` on Android) wraps the synchronous calls.
- All operations go through `frontend::commands` to ensure undo/redo registration and event emission.

## MobileBackend

The entry point is the `MobileBackend` object. It owns the `AppContext` (database, event hub, undo/redo manager) and provides all operations as methods.

```swift
// Swift
let backend = MobileBackend()
let item = try await backend.createItemAsync(stackId: nil, dto: dto, ownerId: 1, index: 0)
backend.shutdown()
```

```kotlin
// Kotlin
val backend = MobileBackend()
scope.launch {
    val item = backend.createItemAsync(stackId = null, dto = dto, ownerId = 1uL, index = 0)
}
// Later, when done:
backend.shutdown()
```

### Lifecycle

1. `MobileBackend()`: creates database, event hub, starts dispatch thread
2. Use CRUD/feature/undo-redo methods
3. `shutdown()`: stops dispatch thread, releases resources

### Entity Operations

For each entity, the bridge exposes:
- `create_{entity}` / `create_{entity}_multi` (with owner)
- `create_orphan_{entity}` / `create_orphan_{entity}_multi`
- `get_{entity}` / `get_{entity}_multi` / `get_all_{entity}`
- `update_{entity}` / `update_{entity}_multi`
- `update_{entity}_with_relationships` / `update_{entity}_with_relationships_multi`
- `remove_{entity}` / `remove_{entity}_multi`
- `get_{entity}_relationship` / `get_{entity}_relationship_many`
- `get_{entity}_relationship_count` / `get_{entity}_relationship_in_range`
- `set_{entity}_relationship` / `move_{entity}_relationship`

Undoable entities accept an optional `stack_id` parameter.

### Undo/Redo

- `undo(stack_id)` / `redo(stack_id)`
- `can_undo(stack_id)` / `can_redo(stack_id)` (lightweight, UI-thread-safe)
- `create_new_stack()` / `delete_stack(stack_id)`
- `begin_composite(stack_id)` / `end_composite()` / `cancel_composite()` / `try_cancel_composite()`
- `clear_stack(stack_id)` / `clear_all_stacks()`
- `get_stack_size(stack_id)` (lightweight, UI-thread-safe)

### Feature Commands

Feature use case method names include the **feature prefix** to avoid collisions across features. For example, a `save` use case in the `handling_manifest` feature becomes `handling_manifest_save()`. The async wrappers follow the same convention: `handlingManifestSaveAsync()` in Swift/Kotlin. The DTOs and enums generated from a feature use case carry the same prefix, so that feature's `SaveDto` is exported as `MobileHandlingManifestSaveDto`. Types generated from an entity take only the `Mobile` prefix, with no feature name: `MobileTaskDto`, `MobileCreateTaskDto`.

Feature use cases follow one of five patterns depending on their properties:

| Pattern | Properties | Signature |
|---------|-----------|-----------|
| 1 | non-undoable, has DTO in | `fn {feature}_{uc}(dto) -> Result` |
| 2 | non-undoable, no DTO in | `fn {feature}_{uc}() -> Result` |
| 3 | undoable, has DTO in | `fn {feature}_{uc}(stack_id, dto) -> Result` |
| 4 | undoable, no DTO in | `fn {feature}_{uc}(stack_id) -> Result` |
| 5 | long operation | `{feature}_{uc}()` returns an operation id; `{feature}_get_{uc}_progress(id)`, `{feature}_get_{uc}_result(id)` |

Long operations can be cancelled with `cancel_operation(operation_id)`. It returns `true` when the id is known; an operation that had already ended keeps its outcome.

`{feature}_get_{uc}_result(id)` is what a caller polls. Its five answers are distinct, and every one but "still running" is final:

| Operation | Rust | Kotlin | Swift |
|-----------|------|--------|-------|
| still running | `Ok(None)` | `null` | `nil` |
| completed | `Ok(Some(dto))` | the DTO | the DTO |
| failed | `Err(MobileError::OperationFailed { reason, detail })` | throws `MobileException.OperationFailed` | throws `MobileError.OperationFailed(reason:detail:)` |
| cancelled | `Err(MobileError::OperationCancelled)` | throws `MobileException.OperationCancelled` | throws `MobileError.OperationCancelled` |
| unknown id | `Err(MobileError::OperationNotFound { operation_id })` | throws `MobileException.OperationNotFound` | throws `MobileError.OperationNotFound(operationId:)` |

A use case without an output DTO has nothing to return, so its result method returns a boolean instead: `false` while it runs, `true` once it has completed. It fails the same way.

The method asks the frontend getter of the use case, then reads the operation's status from the long operation manager, and the status decides: a result is returned only for an operation that completed, the `reason` of a failure is the operation's own message and its `detail` that message with the causes (`"export: disk full"`, the `detail` the `LongOperationFailed` event carries), and a failure or cancellation that lands between the two reads is reported as what it is. If the operation completed between the two reads the getter is asked once more, so a single call never answers "still running" for an operation that had ended when it returned.

A result the use case stores for itself with `store_operation_result()` before it ends (a partial result) is never returned by a result method. Rust code that wants it reads `frontend::commands::long_operation_commands::get_operation_result()`.

The bridge reads the detail of a failure through `LongOperationManager::get_operation_outcome()`, so it needs `common/src/long_operation.rs` generated by the same version of Qleany. Because the status is asked of the manager, a bridge regenerated with that file answers the same way over feature and frontend crates generated by Qleany 2.1.0 or older, whose getters return `Ok(None)` for an operation that failed, was cancelled or is unknown, and a stored partial result otherwise. The manager remembers how the 64 most recently finished operations ended (`set_finished_retention()` on `ctx.long_operation_manager` changes the number); an operation forgotten past that is `OperationNotFound`, like one never issued. The bound must exceed the number of operations that can end before a listener handles an end: events reach the listener through a queue, and a `LongOperationCompleted` handled after as many other ends as the retention finds the result gone (its result method answers `OperationNotFound`). A listener that needs the result asks for it when it handles the event; a caller that polls polls within that window, or the application raises the bound.

```kotlin
suspend fun export(backend: MobileBackend, dto: MobileProjectManagementExportProjectDataDto): MobileProjectManagementExportResultDto {
    val id = backend.projectManagementExportProjectDataAsync(dto)
    while (true) {
        // Throws once the operation has failed or been cancelled.
        backend.projectManagementGetExportProjectDataResultAsync(id)?.let { return it }
        delay(100)
    }
}
```

An id the backend does not know is reported as `OperationFailed` too.

## Event System

### Event Listener

Register a callback to receive all events:

```swift
class MyListener: MobileEventListener {
    func onEvent(event: MobileEvent) {
        switch event.kind {
        case .itemCreated, .itemUpdated:
            refreshItems()
        case .undoPerformed, .redoPerformed:
            refreshAll()
        default: break
        }
    }
}
backend.setEventListener(listener: MyListener())
```

### Auto-Save Listener

Register a callback that fires on any mutation of saved data: an entity created, updated or removed, unless the manifest declares that entity [`transient`](manifest-reference.md#transient-entities). Search results, recent files and other session state belong there; without the flag, every row a search writes asks for a save of a document that has not changed.

A saved entity that owns transient rows, or points at one, reports an `Updated` for its relationship list whenever such a row is created under it, removed or linked. The listener does not fire for that event either: it names the relationship field in its `data`, and the rows listed are not saved. A search that fills result rows under a saved root therefore asks for no save, from the first row to the last.

The listener decides like `frontend::flat_event::is_mutation_event()`, on entity events only. The bridge carries that decision itself, generated from the manifest it was generated from, so it does not need a `frontend` crate recent enough to have the function. Two consequences:

- Loading or closing a document creates and removes saved entities like any edit does, so the listener fires then too. Register it once the document is loaded, or ignore the calls made while a load or a close is running.
- A feature use case that writes through the generated repositories is covered by the entity events of the rows it touched. Its own feature event is not a mutation.

The typical pattern is to call a custom `Save` feature use case that serializes the in-memory state to disk (e.g. writing the manifest YAML, exporting to a file, or persisting to a platform store).

Since `on_save_needed` fires on every single mutation, **debouncing is essential**: you don't want to write to disk on every keystroke. A common approach is to set a dirty flag and flush after a short delay (e.g. 500ms to 2s of inactivity), or on app backgrounding.

```swift
class AutoSaver: MobileAutoSaveListener {
    private var saveWorkItem: DispatchWorkItem?
    private let backend: MobileBackend

    init(backend: MobileBackend) { self.backend = backend }

    func onSaveNeeded() {
        // Called on background thread: debounce before saving
        saveWorkItem?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            // Call your custom "Save" feature use case
            try? self.backend.handlingManifestSave(dto: MobileHandlingManifestSaveDto(manifestPath: currentManifestPath))
        }
        saveWorkItem = work
        DispatchQueue.global().asyncAfter(deadline: .now() + 1.0, execute: work)
    }
}
backend.setAutoSaveListener(listener: AutoSaver(backend: backend))
```

```kotlin
class AutoSaver(
    private val backend: MobileBackend,
    private val scope: CoroutineScope
) : MobileAutoSaveListener {
    private var saveJob: Job? = null

    override fun onSaveNeeded() {
        // Called on background thread: debounce before saving
        saveJob?.cancel()
        saveJob = scope.launch {
            delay(1000)
            withContext(Dispatchers.IO) {
                // Call your custom "Save" feature use case
                runCatching { backend.handlingManifestSave(MobileHandlingManifestSaveDto(manifestPath = currentManifestPath)) }
            }
        }
    }
}
backend.setAutoSaveListener(AutoSaver(backend, lifecycleScope))
```

The `Save` use case itself is a custom feature you define in your manifest. Qleany generates the controller, DTO, and UoW scaffolding. The implementation typically serializes entities back to whatever format your app uses (YAML manifest, JSON file, SQLite, etc.).

### Sole Consumer Constraint

Flume channels are MPMC (competing consumers). The `MobileBackend` takes the only receiver from the `EventHub`. Do **not** instantiate `EventHubClient` or call `start_event_loop()` alongside `MobileBackend`.

## Type Names

Every type of the bridge is named after what it mirrors, with a `Mobile` prefix:

| Declared in the manifest | Bridge type |
|--------------------------|-------------|
| entity `Car` | `MobileCarDto`, `MobileCreateCarDto`, `MobileCarRelationshipField`, `MobileCarRelationshipDto` |
| entity enum `CarStatus` | `MobileCarStatus` |
| DTO `ImportDto` of feature `fleet_admin` | `MobileFleetAdminImportDto` |
| enum `Format` of feature `fleet_admin`'s DTOs | `MobileFleetAdminFormat` |

UniFFI exports one symbol per type name for the whole crate, so two declarations that give the same name cannot both be generated: an entity enum `FleetAdminFormat` next to the last row above, for instance. `qleany check` refuses such a manifest when a mobile target is enabled (rule **C51**) and names the two declarations.

## Custom Types

### MobileDateTime

`chrono::DateTime<Utc>` is mapped to platform-native types via UniFFI:
- Swift: `Date` (via `timeIntervalSince1970`)
- Kotlin: `java.time.Instant` (via `toEpochMilli`)

### MobileError

All fallible methods return `MobileError`:
- `OperationFailed { reason, detail }`: a failure. `detail` is the whole account, the error and each of its causes. `reason` is, for a long operation's result method, the error's own message without its causes (the text to read a tag from), and for any other method the same whole account as `detail`
- `NotFound { entity, id }`: entity not found
- `OperationCancelled`: a long operation was cancelled, so it has no result
- `OperationNotFound { operation_id }`: the long operation manager knows no operation of this id: it was never issued, or it ended and was forgotten since, past the manager's retention of finished operations (64 unless the application sets it)

In Kotlin each variant is an exception (`MobileException.OperationFailed`), so read `e.reason` and `e.detail`; `e.message` is the text UniFFI builds from the fields. In Swift, match `catch MobileError.OperationFailed(let reason, let detail)`. The field is not called `message` because a Kotlin exception already has a member of that name, and a field redeclaring it does not compile.

## Async Wrappers

Every method that touches the database has a generated async variant. Feature use case async methods include the feature prefix in camelCase:
- Swift: `{featureUc}Async()` methods using `Task.detached` (e.g., `handlingManifestSaveAsync()`)
- Kotlin: `{featureUc}Async()` suspend functions using `withContext(Dispatchers.IO)` (e.g., `handlingManifestSaveAsync()`)

Lightweight methods (`can_undo`, `can_redo`, `get_stack_size`, `shutdown`, `cancel_operation`) stay synchronous. They are safe to call from the UI thread.

## Testing

Integration tests run without a device or emulator:

```bash
# Rust tests
cargo test -p mobile_bridge

# Swift tests (requires Xcode)
swift test

# Kotlin tests (requires Gradle)
./gradlew test
```

## In-Memory Constraint

The entire dataset must fit in memory. This is appropriate for document-oriented apps under ~100MB working set. For larger datasets, consider pagination via `get_*_relationship_in_range`.
