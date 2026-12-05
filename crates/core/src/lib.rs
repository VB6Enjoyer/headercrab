//! Core types for HeaderCrab: the metadata model, edits to it, and the
//! trait every platform backend implements.
//!
//! Nothing in here touches files. Backends (the Windows Property System,
//! and a portable one for Linux) do the reading and writing.

mod backend;
mod error;
mod media;
mod metadata;
mod query;
pub mod rating;
mod summary;

pub use backend::{MetadataBackend, WriteOptions};
pub use error::{Error, Result};
pub use media::MediaKind;
pub use metadata::{Field, ListField, Metadata, MetadataPatch};
pub use query::Query;
pub use summary::{ListSummary, Shared, Summary};
