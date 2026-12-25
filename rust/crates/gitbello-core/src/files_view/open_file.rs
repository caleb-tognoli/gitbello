//! A file opened in the Files view, as read by a job: its content with
//! everything its viewer needs (the syntax and line states of a text, the
//! document of a Markdown file, a picture's bytes).
//!
//! The diff viewers show it: as a diff without changes of the whole file
//! (what "Show file" makes of a rename's card), so a text's lines, Find, the
//! minimap and the Markdown preview work on it as they do on a diff.

use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use super::listing::{parents, EntryKind};
use crate::backend::{BlobAt, GitBackend};
use crate::blame::LARGE_BLAME_BYTES;
use crate::diff::image::{ImageFormat, ImageSides, SideImage, MAX_IMAGE_BYTES};
use crate::diff::markdown::{self, MarkdownDiff};
use crate::diff::{encoding, looks_binary, FileDiff, OldFile, BINARY_SNIFF_BYTES};
use crate::draft::MAX_DRAFT_BYTES;
use crate::files::{self, FileKind};
use crate::git::{CancelToken, GitError, GitErrorKind};
use crate::highlight::hints::{line_text, HINT_LINES};
use crate::highlight::{detect, LineStates, Syntax};

/// A link checked out as a plain file is no longer than the longest path.
const LINK_BYTES: u64 = 4096;

/// What opening a path found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenKind {
    /// Also a link's: the path it points to.
    Text,
    Image,
    Binary {
        bytes: u64,
    },
    /// Not read for its size; it can be asked for all the same.
    TooLarge {
        bytes: u64,
    },
    /// The version has no such file (deleted, or not there yet).
    Missing,
    /// Another repository, at the commit `oid`.
    Submodule {
        oid: String,
    },
    /// A repository in the folder that is no submodule of it.
    Repository,
}

impl OpenKind {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::Binary { .. } => "binary",
            Self::TooLarge { .. } => "too_large",
            Self::Missing => "missing",
            Self::Submodule { .. } => "submodule",
            Self::Repository => "repo",
        }
    }
}

/// Why a text file of the working copy cannot be typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnly {
    /// Over [`MAX_DRAFT_BYTES`].
    TooLarge,
    /// Shown decoded: its lines are not the file's bytes.
    Utf16,
    NotUtf8,
    Link,
}

impl ReadOnly {
    pub fn id(self) -> &'static str {
        match self {
            Self::TooLarge => "too_large",
            Self::Utf16 => "utf16",
            Self::NotUtf8 => "not_utf8",
            Self::Link => "link",
        }
    }

    /// Of a file that holds `bytes`.
    fn of(bytes: &[u8]) -> Option<Self> {
        if encoding::Encoding::of(bytes).is_utf16() {
            Some(Self::Utf16)
        } else if bytes.len() > MAX_DRAFT_BYTES {
            Some(Self::TooLarge)
        } else if std::str::from_utf8(bytes).is_err() {
            Some(Self::NotUtf8)
        } else {
            None
        }
    }
}

/// How a working-copy file looked on disk when it was read: the same stamp
/// later means the same content. To the second on SSH hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stamp {
    Missing,
    File {
        len: u64,
        modified: Option<SystemTime>,
    },
    Link(String),
}

/// A file as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFile {
    pub kind: OpenKind,
    /// A symbolic link: the text is where it points.
    pub link: bool,
    /// Why its text cannot be typed in.
    pub read_only: Option<ReadOnly>,
    /// Changes when the content does (`None`: nothing was read).
    pub id: Option<String>,
    pub diff: FileDiff,
    pub text: Option<Arc<OldFile>>,
    pub syntax: Syntax,
    pub states: Option<Arc<LineStates>>,
    pub markdown: Option<Arc<MarkdownDiff>>,
    pub images: Option<ImageSides>,
}

impl OpenFile {
    fn new(kind: OpenKind) -> Self {
        Self {
            kind,
            link: false,
            read_only: None,
            id: None,
            diff: FileDiff::default(),
            text: None,
            syntax: Syntax::plain(),
            states: None,
            markdown: None,
            images: None,
        }
    }

    /// One that is not there.
    pub(crate) fn missing() -> Self {
        Self::new(OpenKind::Missing)
    }

    pub(crate) fn too_large(bytes: u64) -> Self {
        Self {
            diff: FileDiff::too_large(usize::try_from(bytes).unwrap_or(usize::MAX)),
            ..Self::new(OpenKind::TooLarge { bytes })
        }
    }

    fn binary(bytes: u64) -> Self {
        Self {
            diff: FileDiff::binary_file(bytes),
            ..Self::new(OpenKind::Binary { bytes })
        }
    }

    /// A link that points to `target`.
    fn link(target: String, id: String) -> Self {
        Self {
            link: true,
            read_only: Some(ReadOnly::Link),
            ..Self::text(target.into_bytes(), id, Syntax::plain(), None, &|| false)
        }
    }

    fn text(
        text: Vec<u8>,
        id: String,
        syntax: Syntax,
        markdown: Option<MarkdownDiff>,
        stop: &dyn Fn() -> bool,
    ) -> Self {
        let states = (syntax != Syntax::plain())
            .then(|| LineStates::of_text(&syntax, &text, stop))
            .flatten()
            .map(Arc::new);
        Self {
            diff: FileDiff::whole_file(&id),
            text: Some(Arc::new(OldFile::new(id.clone(), text))),
            syntax,
            states,
            markdown: markdown.map(Arc::new),
            id: Some(id),
            ..Self::new(OpenKind::Text)
        }
    }

    /// The file `bytes` of `path`, with `id` naming the content.
    pub(crate) fn of_bytes(
        path: &Path,
        bytes: Vec<u8>,
        id: String,
        stop: &dyn Fn() -> bool,
    ) -> Self {
        let size = bytes.len() as u64;
        // Not what its name says (a Git LFS pointer): as it reads.
        if let Some(format) = ImageFormat::for_path(path).filter(|f| f.matches(&bytes)) {
            return Self {
                diff: FileDiff::binary_file(size),
                images: Some(ImageSides {
                    format,
                    old: SideImage::Missing,
                    new: SideImage::from_bytes(format, bytes, id.clone()),
                }),
                id: Some(id),
                ..Self::new(OpenKind::Image)
            };
        }
        let read_only = ReadOnly::of(&bytes);
        let text = encoding::text_for_diff(bytes);
        if looks_binary(&text) {
            return Self {
                id: Some(id),
                ..Self::binary(size)
            };
        }
        let syntax = syntax_of(path, &text);
        let markdown = markdown::file_document(path, &text);
        Self {
            read_only,
            ..Self::text(text, id, syntax, markdown, stop)
        }
    }
}

/// How the `text` of the file at `path` is coloured.
pub(crate) fn syntax_of(path: &Path, text: &[u8]) -> Syntax {
    let hints: Vec<String> = text
        .split(|&b| b == b'\n')
        .take(HINT_LINES)
        .map(line_text)
        .collect();
    Syntax::new(detect(path, hints.first().map(String::as_str)), &hints)
}

/// The [`OpenFile::id`] of a working-copy file that holds `bytes`.
pub(crate) fn content_id(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    format!("file:{:016x}", hasher.finish())
}

/// What to read, and what is known of it.
#[derive(Debug, Clone)]
pub struct Request {
    /// The commit read; `None` for the working copy.
    pub oid: Option<String>,
    pub path: String,
    /// What the tree says it is.
    pub kind: Option<EntryKind>,
    /// Read whatever its size.
    pub full: bool,
    /// The stamp and id of the content shown: the same again is not read.
    pub stamp: Option<Stamp>,
    pub id: Option<String>,
}

/// What a read found.
#[derive(Debug)]
pub struct Opened {
    /// The working copy's file as it was just before the read.
    pub stamp: Option<Stamp>,
    /// `None`: the content is the one shown.
    pub file: Option<OpenFile>,
}

impl Request {
    /// Reads the file in `toplevel`.
    pub fn read(
        &self,
        backend: &dyn GitBackend,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Opened, GitError> {
        let opened = match &self.oid {
            Some(oid) => Opened {
                stamp: None,
                file: Some(self.read_blob(backend, toplevel, oid, cancel)?),
            },
            None => self.read_working(backend, toplevel, cancel)?,
        };
        let same = |file: &OpenFile| file.id.is_some() && file.id == self.id;
        Ok(Opened {
            file: opened.file.filter(|file| !same(file)),
            ..opened
        })
    }

    fn limit(&self) -> usize {
        match ImageFormat::for_path(Path::new(&self.path)) {
            _ if self.full => usize::MAX,
            Some(_) => MAX_IMAGE_BYTES,
            None => LARGE_BLAME_BYTES,
        }
    }

    fn read_working(
        &self,
        backend: &dyn GitBackend,
        toplevel: &Path,
        cancel: &CancelToken,
    ) -> Result<Opened, GitError> {
        let full = toplevel.join(&self.path);
        let missing = || Ok(OpenFile::new(OpenKind::Missing));
        let failed = |err: io::Error| {
            GitError::new(
                format!("read {}", self.path),
                GitErrorKind::Io,
                err.to_string(),
            )
        };
        // The tree doesn't list it: it may be another version's, in what is
        // a link to a folder here. git doesn't look behind those either.
        if self.kind.is_none() {
            let folders: Vec<_> = parents(&self.path).map(|p| toplevel.join(p)).collect();
            let found = files::metadata_many(&folders).map_err(failed)?;
            if found.iter().flatten().any(|m| m.symlink) {
                return self.stamped(Stamp::Missing, missing);
            }
        }
        let meta = match files::metadata(&full) {
            Ok(meta) => Some(meta),
            Err(err) if is_absent(&err) => None,
            Err(err) => return Err(failed(err)),
        };
        // A link to nothing has no metadata either.
        if meta.as_ref().is_none_or(|m| m.symlink) {
            if let Ok(target) = files::link_target(&full) {
                let stamp = Stamp::Link(target.clone());
                let file = OpenFile::link(target.clone(), format!("link:{target}"));
                return self.stamped(stamp, || Ok(file));
            }
        }
        let Some(meta) = meta else {
            return self.stamped(Stamp::Missing, missing);
        };
        if meta.kind == FileKind::Dir {
            // Its commit changes without the folder's own stamp.
            let kind = match backend.entry_at(toplevel, None, &self.path, cancel)? {
                Some((EntryKind::Submodule, oid)) => OpenKind::Submodule { oid },
                _ if files::exists(full.join(".git")) => OpenKind::Repository,
                _ => OpenKind::Missing,
            };
            return Ok(Opened {
                stamp: None,
                file: Some(OpenFile::new(kind)),
            });
        }
        let stamp = Stamp::File {
            len: meta.len,
            modified: meta.modified,
        };
        self.stamped(stamp, || {
            if usize::try_from(meta.len).map_or(true, |len| len > self.limit()) {
                let (head, _) =
                    files::read_limited(&full, BINARY_SNIFF_BYTES as u64).map_err(failed)?;
                return Ok(self.oversized(&head, meta.len));
            }
            let bytes = files::read(&full).map_err(failed)?;
            let id = content_id(&bytes);
            let mut kind = self.kind;
            if kind.is_none() && meta.len <= LINK_BYTES {
                let entry = backend.entry_at(toplevel, None, &self.path, cancel)?;
                kind = entry.map(|(kind, _)| kind);
            }
            Ok(self.of_bytes(bytes, kind, id, cancel))
        })
    }

    /// The file `read` reads, unless its stamp is the one shown.
    fn stamped(
        &self,
        stamp: Stamp,
        read: impl FnOnce() -> Result<OpenFile, GitError>,
    ) -> Result<Opened, GitError> {
        let file = if self.stamp.as_ref() == Some(&stamp) {
            None
        } else {
            Some(read()?)
        };
        Ok(Opened {
            stamp: Some(stamp),
            file,
        })
    }

    fn read_blob(
        &self,
        backend: &dyn GitBackend,
        toplevel: &Path,
        oid: &str,
        cancel: &CancelToken,
    ) -> Result<OpenFile, GitError> {
        let entry = |oid| backend.entry_at(toplevel, Some(oid), &self.path, cancel);
        let kind = match self.kind {
            Some(kind) => Some(kind),
            None => entry(oid)?.map(|(kind, _)| kind),
        };
        let spec = format!("{oid}:{}", self.path);
        match backend.blob_at(toplevel, &spec, self.limit(), cancel)? {
            BlobAt::Read { oid, bytes } => Ok(self.of_bytes(bytes, kind, oid, cancel)),
            BlobAt::TooLarge { oid, size } => {
                let head = backend.blob_head(toplevel, &oid, BINARY_SNIFF_BYTES, cancel)?;
                Ok(self.oversized(&head.unwrap_or_default(), size))
            }
            BlobAt::Missing => Ok(OpenFile::new(match entry(oid)? {
                Some((EntryKind::Submodule, oid)) => OpenKind::Submodule { oid },
                _ => OpenKind::Missing,
            })),
        }
    }

    fn of_bytes(
        &self,
        bytes: Vec<u8>,
        kind: Option<EntryKind>,
        id: String,
        cancel: &CancelToken,
    ) -> OpenFile {
        // As git stores it; also on disk where links are written as files.
        if kind == Some(EntryKind::Link) {
            return OpenFile::link(String::from_utf8_lossy(&bytes).into_owned(), id);
        }
        OpenFile::of_bytes(Path::new(&self.path), bytes, id, &|| cancel.is_cancelled())
    }

    /// A file past the limit: a binary one is not worth reading at any size,
    /// unless it is a picture.
    fn oversized(&self, head: &[u8], bytes: u64) -> OpenFile {
        let picture = ImageFormat::for_path(Path::new(&self.path)).is_some();
        let utf16 = encoding::Encoding::of(head).is_utf16();
        if looks_binary(head) && !picture && !utf16 {
            OpenFile::binary(bytes)
        } else {
            OpenFile::too_large(bytes)
        }
    }
}

/// Not there, or under a path that is a file.
fn is_absent(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}
