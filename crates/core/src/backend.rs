use std::path::Path;

use crate::{Field, Metadata, Result};

/// Reads and writes metadata for one platform.
pub trait MetadataBackend {
    /// Reads every field HeaderCrab knows about. Fields the file doesn't
    /// have come back empty.
    fn read(&self, path: &Path) -> Result<Metadata>;

    /// Writes only `fields` from `metadata`, leaving the file's other
    /// fields untouched. An empty value clears that field.
    fn write(&self, path: &Path, metadata: &Metadata, fields: &[Field]) -> Result<()>;
}
