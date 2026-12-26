//! Input sources for KoiLang parsing.
//!
//! This module provides different input sources for the parser, including
//! file-based, string-based, and streaming input.

use super::decode_buf_reader::DecodeBufReader;
use encoding_rs::Encoding;
use std::fs::File;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Encoding error handling strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingErrorStrategy {
    /// Strict mode: return an error when encoding conversion fails.
    Strict,
    /// Replace mode: replace invalid characters with replacement characters.
    Replace,
    /// Ignore mode: skip invalid characters during conversion.
    Ignore,
}

/// Trait for text input sources.
pub trait TextInputSource {
    /// Get the next physical line from the input source.
    fn next_line(&mut self) -> io::Result<Option<String>>;

    /// Get the source name (e.g., filename) for diagnostics.
    fn source_name(&self) -> String {
        "<string>".into()
    }
}

impl<T: TextInputSource + ?Sized> TextInputSource for Box<T> {
    fn next_line(&mut self) -> io::Result<Option<String>> {
        self.as_mut().next_line()
    }

    fn source_name(&self) -> String {
        self.as_ref().source_name()
    }
}

impl<T: TextInputSource + ?Sized> TextInputSource for Arc<Mutex<T>> {
    fn next_line(&mut self) -> io::Result<Option<String>> {
        self.as_ref()
            .lock()
            .map_err(|e| io::Error::other(format!("{}", e)))?
            .next_line()
    }

    fn source_name(&self) -> String {
        self.as_ref()
            .lock()
            .map(|s| s.source_name())
            .unwrap_or("<string>".into())
    }
}

/// Input source that reads from a file with encoding support.
pub struct FileInputSource {
    reader: DecodeBufReader<File>,
    encoding_strategy: EncodingErrorStrategy,
    filename: PathBuf,
}

impl FileInputSource {
    /// Create a new file input source with UTF-8 decoding and replacement error strategy.
    pub fn new<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        Self::with_encoding(path, None, EncodingErrorStrategy::Replace)
    }

    /// Create a new file input source with specified encoding and error strategy.
    pub fn with_encoding<P: AsRef<Path>>(
        path: P,
        encoding: Option<&'static Encoding>,
        strategy: EncodingErrorStrategy,
    ) -> io::Result<Self> {
        let filename = path.as_ref().to_path_buf();
        let file = File::open(path)?;
        let enc = encoding.unwrap_or(encoding_rs::UTF_8);
        let reader = DecodeBufReader::with_encoding_and_strategy(file, enc, strategy);
        Ok(Self {
            reader,
            filename,
            encoding_strategy: strategy,
        })
    }
}

impl TextInputSource for FileInputSource {
    fn next_line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => {
                let has_err = line.contains('\u{FFFD}');
                match self.encoding_strategy {
                    EncodingErrorStrategy::Strict if has_err => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Invalid encoding detected in strict mode",
                        ));
                    }
                    EncodingErrorStrategy::Replace if has_err => {
                        line = line.replace('\u{FFFD}', "?");
                    }
                    EncodingErrorStrategy::Ignore if has_err => {
                        line = line.replace('\u{FFFD}', "");
                    }
                    _ => {}
                }
                Ok(Some(line.replace("\r\n", "\n")))
            }
            Err(e) => Err(e),
        }
    }

    fn source_name(&self) -> String {
        self.filename.to_str().unwrap_or("<unknown>").to_owned()
    }
}

/// Input source that reads from an in-memory string.
pub struct StringInputSource {
    lines: std::vec::IntoIter<String>,
}

impl StringInputSource {
    /// Create a new string input source.
    pub fn new(content: &str) -> Self {
        let normalized = content.replace("\r\n", "\n");
        let lines: Vec<String> = normalized
            .split_inclusive('\n')
            .map(|s| s.to_string())
            .collect();
        Self {
            lines: lines.into_iter(),
        }
    }
}

impl TextInputSource for StringInputSource {
    fn next_line(&mut self) -> io::Result<Option<String>> {
        Ok(self.lines.next())
    }
}

/// Input source wrapping any [`BufRead`] reader.
pub struct BufReadWrapper<R: BufRead>(pub R);

impl<R: BufRead> TextInputSource for BufReadWrapper<R> {
    fn next_line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        match self.0.read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(line.replace("\r\n", "\n"))),
            Err(e) => Err(e),
        }
    }
}

/// A logical line assembled from one or more physical lines joined by trailing `\\\n`.
pub(crate) struct LogicalLine {
    /// 1-based starting physical line number.
    pub start_line: usize,
    /// Document byte offset where `text` starts.
    pub base_offset: usize,
    /// Accumulated logical line text.
    pub text: String,
}

pub(crate) struct Input<T: TextInputSource> {
    pub source: T,
    pub line_number: usize,
    pub byte_offset: usize,
}

impl<T: TextInputSource> Input<T> {
    pub fn new(source: T) -> Self {
        Self {
            source,
            line_number: 1,
            byte_offset: 0,
        }
    }

    pub fn next_line(&mut self) -> io::Result<Option<LogicalLine>> {
        let mut line_cache = String::new();
        let start_line = self.line_number;
        let base_offset = self.byte_offset;
        loop {
            match self.source.next_line() {
                Ok(Some(line)) => {
                    self.line_number += 1;
                    self.byte_offset += line.len();
                    line_cache.push_str(&line);
                    if !line.ends_with("\\\n") {
                        break Ok(Some(LogicalLine {
                            start_line,
                            base_offset,
                            text: line_cache,
                        }));
                    }
                }
                Ok(None) => {
                    if line_cache.is_empty() {
                        break Ok(None);
                    } else {
                        break Ok(Some(LogicalLine {
                            start_line,
                            base_offset,
                            text: line_cache,
                        }));
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }
}

impl<T: TextInputSource> AsRef<T> for Input<T> {
    fn as_ref(&self) -> &T {
        &self.source
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn test_buf_read_wrapper() {
        let data = "line1\nline2\r\nline3";
        let cursor = Cursor::new(data);
        let mut source = BufReadWrapper(cursor);

        assert_eq!(source.next_line().unwrap(), Some("line1\n".to_string()));
        assert_eq!(source.next_line().unwrap(), Some("line2\n".to_string()));
        assert_eq!(source.next_line().unwrap(), Some("line3".to_string()));
        assert_eq!(source.next_line().unwrap(), None);
    }

    #[test]
    fn test_input_line_continuation_and_offsets() {
        let content = "line1\\\n continued\nline2";
        let source = StringInputSource::new(content);
        let mut input = Input::new(source);

        let l1 = input.next_line().unwrap().unwrap();
        assert_eq!(l1.start_line, 1);
        assert_eq!(l1.base_offset, 0);
        assert_eq!(l1.text, "line1\\\n continued\n");
        assert_eq!(input.line_number, 3);

        let l2 = input.next_line().unwrap().unwrap();
        assert_eq!(l2.start_line, 3);
        assert_eq!(l2.base_offset, l1.text.len());
        assert_eq!(l2.text, "line2");

        assert!(input.next_line().unwrap().is_none());
    }

    #[test]
    fn test_file_input_source_encoding_strategies() {
        use std::env;
        use std::fs;

        let mut path = env::temp_dir();
        path.push("koi_test_encoding_v3.txt");

        let invalid_utf8 = b"Hello \xFF World\n";
        {
            let mut file = File::create(&path).unwrap();
            file.write_all(invalid_utf8).unwrap();
        }

        {
            let mut source = FileInputSource::new(&path).unwrap();
            assert_eq!(source.next_line().unwrap().unwrap(), "Hello ? World\n");
        }
        {
            let mut source =
                FileInputSource::with_encoding(&path, None, EncodingErrorStrategy::Ignore).unwrap();
            assert_eq!(source.next_line().unwrap().unwrap(), "Hello  World\n");
        }
        {
            let mut source =
                FileInputSource::with_encoding(&path, None, EncodingErrorStrategy::Strict).unwrap();
            let result = source.next_line();
            assert!(result.is_err());
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        }

        let _ = fs::remove_file(path);
    }

    #[test]
    fn test_box_and_arc_mutex_text_input_source() {
        let mut boxed: Box<dyn TextInputSource> = Box::new(StringInputSource::new("a\nb"));
        assert_eq!(boxed.source_name(), "<string>");
        assert_eq!(boxed.next_line().unwrap(), Some("a\n".to_string()));

        let mut arc_source: Arc<Mutex<StringInputSource>> =
            Arc::new(Mutex::new(StringInputSource::new("x\ny")));
        assert_eq!(arc_source.source_name(), "<string>");
        assert_eq!(arc_source.next_line().unwrap(), Some("x\n".to_string()));
    }
}
