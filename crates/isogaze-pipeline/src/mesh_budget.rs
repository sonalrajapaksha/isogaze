use crate::{CaseError, DISK_BYTES};
use isogaze_core::graph::CancellationToken;
use std::{fs, io::Read, path::Path};

const TEXT_BYTES: u64 = DISK_BYTES / 2;
pub(crate) const ENTRIES: u64 = DISK_BYTES / 8;

pub(crate) struct MeshBudget<'a> {
    bytes: u64,
    entries: u64,
    token: &'a CancellationToken,
}

impl<'a> MeshBudget<'a> {
    pub(crate) fn new(token: &'a CancellationToken) -> Self {
        Self {
            bytes: TEXT_BYTES,
            entries: ENTRIES,
            token,
        }
    }

    pub(crate) fn read_text(&mut self, path: &Path, label: &str) -> Result<String, CaseError> {
        self.require_active()?;
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| file.take(self.bytes + 1).read_to_end(&mut bytes))
            .map_err(|error| invalid(label, error.to_string()))?;
        self.bytes = self
            .bytes
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| invalid(label, format!("mesh exceeds {TEXT_BYTES} bytes")))?;
        String::from_utf8(bytes).map_err(|_| invalid(label, "expected ASCII text"))
    }

    pub(crate) fn charge(&mut self, entries: u64) -> Result<(), String> {
        self.entries = self
            .entries
            .checked_sub(entries)
            .ok_or_else(|| format!("the mesh has more than {ENTRIES} entries"))?;
        Ok(())
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    pub(crate) fn require_active(&self) -> Result<(), CaseError> {
        if self.is_cancelled() {
            Err(CaseError::Cancelled)
        } else {
            Ok(())
        }
    }
}

pub(crate) fn invalid(file: &str, detail: impl Into<String>) -> CaseError {
    CaseError::InvalidMesh {
        file: file.into(),
        detail: detail.into(),
    }
}
