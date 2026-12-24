//! Repositorios Git mediante el `git` y el `gh` instalados. Sin interfaz.
pub mod command;
pub mod graph;
pub mod head;
mod json;
pub mod pr;
pub mod repo;

pub use command::{find, run, CommandResult};
pub use graph::{layout, GraphRow, GraphSegment};
pub use pr::{Lookup, PullRequest, RemoteHost};
pub use repo::*;
