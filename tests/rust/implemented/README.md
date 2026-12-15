# Implemented use cases

The use cases Qleany generates are `unimplemented!()` scaffolds: the developer
writes their bodies, and Qleany does not touch them again. A long operation
that only ever panics shows one of the ways it can end, so the functional
tests could not follow one that completes or is cancelled.

The files here are such bodies, written by hand for the Rust example
(`examples/rust/full`). `run_tests.sh` copies this tree over
`tests/rust/tested_project/` after generating it, each file replacing the
scaffold of the same path. Every other use case stays a scaffold, which
`test_feature_use_cases.rs` and the failure tests of `test_long_operation.rs`
rely on.

A file here keeps the traits and the constructor of its scaffold, since the
generated controller and unit of work are written against them. If a template
changes those, the copy stops compiling and says so.

`crates/teksilo_ui/tests/list_model_floats.rs` is not a use case: it is a test
of a generated Teksilo list model on the example's own entities (a project's
`budget`), which a generated test cannot know. It is copied the same way.
