//! What Pitwall does with its agents, written down: the command lines and the environment every
//! road starts Claude Code and Codex with (`lines`), and the files that name them (`files`). Both
//! break silently and can't be taken back: an agent started without its read-only sandbox, a
//! session opened with another account's folder, a settings file the version before can't read.
//!
//! The lines are taken where they leave Pitwall, not from the functions that build them: the test
//! runs itself again as a process of its own in a made-up home, where `claude`, `codex` and the
//! user's shell are stand-ins (`world`) that write down what they were given. It drives the core by
//! the roads the window, the board and the radio take, so how the commands are built may change
//! freely: what reaches the agent may not.
//!
//! What is expected lies beside this file and is never written by the tests: a record that differs
//! is put into a temporary file and named, for the eye to compare.

mod files;
mod lines;
mod world;
