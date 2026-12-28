//! Source file tracking and UTF-8 byte-offset spans for all VELO compiler stages.

use std::fmt;

/// Compact identifier for a source file loaded into a [`SourceMap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FileId(pub u32);

/// Half-open UTF-8 byte span `[start, end)` within a specific [`FileId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub const DUMMY: Self = Self {
        file: FileId(0),
        start: 0,
        end: 0,
    };

    pub const fn new(file: FileId, start: u32, end: u32) -> Self {
        Self { file, start, end }
    }

    /// Merges two spans from the same file into the minimal enclosing span.
    pub const fn merge(self, other: Self) -> Self {
        let start = if self.start < other.start {
            self.start
        } else {
            other.start
        };
        let end = if self.end > other.end {
            self.end
        } else {
            other.end
        };
        Self {
            file: self.file,
            start,
            end,
        }
    }
}

/// 1-indexed line and column position within a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineCol {
    pub line: u32,
    pub col: u32,
}

impl fmt::Display for LineCol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// In-memory representation of a `.velo` source file with precomputed line index.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub id: FileId,
    pub name: String,
    pub source: String,
    line_starts: Vec<u32>,
}

impl SourceFile {
    pub fn new(id: FileId, name: impl Into<String>, source: impl Into<String>) -> Self {
        let source = source.into();
        let mut line_starts = vec![0u32];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push((idx + 1) as u32);
            }
        }
        Self {
            id,
            name: name.into(),
            source,
            line_starts,
        }
    }

    /// Resolves a UTF-8 byte offset to 1-indexed `(line, column)`.
    pub fn line_col(&self, offset: u32) -> LineCol {
        let clamped = (offset as usize).min(self.source.len()) as u32;
        let line_idx = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx] as usize;
        let col = self.source[line_start..(clamped as usize)].chars().count() + 1;
        LineCol {
            line: (line_idx + 1) as u32,
            col: col as u32,
        }
    }

    /// Returns the text of a 1-indexed line (without trailing `\r`/`\n`).
    pub fn line_text(&self, line_1_indexed: u32) -> Option<&str> {
        let idx = line_1_indexed.checked_sub(1)? as usize;
        let start = *self.line_starts.get(idx)? as usize;
        let end = self
            .line_starts
            .get(idx + 1)
            .map(|&e| e as usize)
            .unwrap_or(self.source.len());
        let slice = &self.source[start..end];
        Some(slice.trim_end_matches(['\r', '\n']))
    }
}

/// Collection of all source files loaded during a compilation session.
#[derive(Debug, Default, Clone)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_file(&mut self, name: impl Into<String>, source: impl Into<String>) -> FileId {
        let id = FileId(self.files.len() as u32);
        self.files.push(SourceFile::new(id, name, source));
        id
    }

    pub fn get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id.0 as usize)
    }

    pub fn line_col(&self, span: Span) -> Option<LineCol> {
        self.get(span.file).map(|f| f.line_col(span.start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_multiline_offsets_accurately() {
        let mut sm = SourceMap::new();
        let id = sm.add_file("test.velo", "let a = 0.1\nlet b = 0.2\n");
        let f = sm.get(id).unwrap();
        assert_eq!(f.line_col(0), LineCol { line: 1, col: 1 });
        assert_eq!(f.line_col(8), LineCol { line: 1, col: 9 });
        assert_eq!(f.line_col(12), LineCol { line: 2, col: 1 });
        assert_eq!(f.line_text(2), Some("let b = 0.2"));
    }
}
