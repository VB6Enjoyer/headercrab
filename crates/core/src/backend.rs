use std::path::Path;

use crate::{Field, Metadata, Result};

/// How a backend saves changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteOptions {
    /// Restore the file's "Date modified" after saving, so editing metadata
    /// doesn't reorder files sorted by date in Explorer.
    pub keep_modified_date: bool,
}

/// Reads and writes metadata for one platform.
pub trait MetadataBackend {
    /// Reads every field HeaderCrab knows about. Fields the file doesn't
    /// have come back empty.
    fn read(&self, path: &Path) -> Result<Metadata>;

    /// Writes only `fields` from `metadata`, leaving the file's other
    /// fields untouched. An empty value clears that field.
    ///
    /// Implementations must leave the original file unchanged if anything
    /// fails, and must not leave temporary files behind.
    fn write(
        &self,
        path: &Path,
        metadata: &Metadata,
        fields: &[Field],
        options: &WriteOptions,
    ) -> Result<()>;
}
