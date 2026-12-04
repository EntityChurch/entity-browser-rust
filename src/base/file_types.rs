//! **What kind of file is this, in a person's words** — one table, read by the
//! Files window's icons, its *Kind* column and its find-by-kind filter (`B-131`).
//!
//! entity-apps drives the same three things from one table (`sdk/sniff.js`
//! `group`), and that is the property worth copying: an icon, a column and a
//! filter that each decided *kind* on their own would disagree about a file.
//!
//! ⚠ **By name, at display time, never stored** — the reasoning
//! [`crate::domain::apps::app_fs::media_for`] carries: two hosts' tables differ, and a guess
//! written into a record would make the same bytes a different entity. The
//! media type comes from that function, so an app's reply and this window agree.

/// A file's kind. Folders are their own kind so a row is one shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Folder,
    Picture,
    Document,
    Spreadsheet,
    Presentation,
    Pdf,
    Text,
    Sound,
    Video,
    Archive,
    Code,
    Other,
}

impl Group {
    /// The `files.kind_*` catalog key — the *Kind* column's words.
    pub fn label_key(self) -> &'static str {
        match self {
            Group::Folder => "files.kind_folder",
            Group::Picture => "files.kind_picture",
            Group::Document => "files.kind_document",
            Group::Spreadsheet => "files.kind_spreadsheet",
            Group::Presentation => "files.kind_presentation",
            Group::Pdf => "files.kind_pdf",
            Group::Text => "files.kind_text",
            Group::Sound => "files.kind_sound",
            Group::Video => "files.kind_video",
            Group::Archive => "files.kind_archive",
            Group::Code => "files.kind_code",
            Group::Other => "files.kind_other",
        }
    }
}

/// The kind a file's name says it is.
pub fn group_of(name: &str) -> Group {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    // Extensions `media_for` does not name, where the kind is still obvious.
    match ext.as_str() {
        "rs" | "py" | "go" | "c" | "h" | "cpp" | "hpp" | "java" | "ts" | "tsx" | "jsx" | "sh" | "toml" | "yaml"
        | "yml" | "rb" | "lua" | "wat" => return Group::Code,
        "jpeg" | "bmp" | "ico" | "avif" | "heic" | "tif" | "tiff" => return Group::Picture,
        "flac" | "m4a" | "aac" | "opus" | "mid" | "midi" => return Group::Sound,
        "mov" | "mkv" | "avi" | "m4v" => return Group::Video,
        "tar" | "gz" | "tgz" | "7z" | "rar" | "xz" | "bz2" | "entitysave" => return Group::Archive,
        "doc" | "rtf" => return Group::Document,
        "xls" => return Group::Spreadsheet,
        "ppt" | "odp" => return Group::Presentation,
        _ => {}
    }
    let media = media_for(name, None);
    match media.as_str() {
        m if m.starts_with("image/") => Group::Picture,
        m if m.starts_with("audio/") => Group::Sound,
        m if m.starts_with("video/") => Group::Video,
        "application/pdf" => Group::Pdf,
        "application/zip" => Group::Archive,
        "text/csv" | "text/tab-separated-values" => Group::Spreadsheet,
        m if m.contains("spreadsheet") => Group::Spreadsheet,
        m if m.contains("presentation") => Group::Presentation,
        m if m.contains("wordprocessing") || m.contains("opendocument.text") => Group::Document,
        "text/markdown" => Group::Document,
        "text/html" | "text/css" | "text/javascript" | "application/json" | "application/xml" => Group::Code,
        "text/plain" => Group::Text,
        _ => Group::Other,
    }
}

/// The find-by-kind filter's choices, in display order — entity-apps' four
/// (`FIND_KINDS`), because they are the four a person searches by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Find {
    Pictures,
    Documents,
    Sound,
    Video,
}

impl Find {
    pub const ALL: [Find; 4] = [Find::Pictures, Find::Documents, Find::Sound, Find::Video];

    pub fn key(self) -> &'static str {
        match self {
            Find::Pictures => "pictures",
            Find::Documents => "documents",
            Find::Sound => "sound",
            Find::Video => "video",
        }
    }

    pub fn from_key(key: &str) -> Option<Find> {
        Find::ALL.into_iter().find(|f| f.key() == key)
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Find::Pictures => "files.find_pictures",
            Find::Documents => "files.find_documents",
            Find::Sound => "files.find_sound",
            Find::Video => "files.find_video",
        }
    }

    /// Does a file of `group` belong under this filter? *Documents* is every
    /// kind a person writes or reads as a page.
    pub fn admits(self, group: Group) -> bool {
        match self {
            Find::Pictures => group == Group::Picture,
            Find::Sound => group == Group::Sound,
            Find::Video => group == Group::Video,
            Find::Documents => matches!(
                group,
                Group::Document | Group::Spreadsheet | Group::Presentation | Group::Pdf | Group::Text
            ),
        }
    }
}

/// The media type nothing more specific is known for.
pub const UNKNOWN_MEDIA: &str = "application/octet-stream";

/// The media type a reply carries (§4): the writer's **declaration** when there
/// is one, else a guess from the name **at display time** — never written into
/// the record (`crate::domain::files::person_files::FileRecord::media_type`: two hosts' extension
/// tables differ, and a guess stored would make the same bytes a different
/// entity). §4's SHOULD is to judge by content; by name is the cheaper half.
pub fn media_for(path: &str, declared: Option<&str>) -> String {
    if let Some(d) = declared.filter(|d| !d.is_empty()) {
        return d.to_string();
    }
    let ext = path.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("txt" | "text" | "log") => "text/plain",
        Some("md" | "markdown") => "text/markdown",
        Some("csv") => "text/csv",
        Some("tsv") => "text/tab-separated-values",
        Some("html" | "htm") => "text/html",
        Some("css") => "text/css",
        Some("js" | "mjs") => "text/javascript",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("zip") => "application/zip",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("ods") => "application/vnd.oasis.opendocument.spreadsheet",
        Some("odt") => "application/vnd.oasis.opendocument.text",
        _ => UNKNOWN_MEDIA,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_its_kind_and_case_does_not_matter() {
        assert_eq!(group_of("Holiday.JPG"), Group::Picture);
        assert_eq!(group_of("notes.md"), Group::Document);
        assert_eq!(group_of("budget.xlsx"), Group::Spreadsheet);
        assert_eq!(group_of("budget.csv"), Group::Spreadsheet);
        assert_eq!(group_of("talk.pptx"), Group::Presentation);
        assert_eq!(group_of("paper.pdf"), Group::Pdf);
        assert_eq!(group_of("song.flac"), Group::Sound);
        assert_eq!(group_of("clip.mov"), Group::Video);
        assert_eq!(group_of("main.rs"), Group::Code);
        assert_eq!(group_of("readme.txt"), Group::Text);
        assert_eq!(group_of("backup.tar.gz"), Group::Archive);
        assert_eq!(group_of("Makefile"), Group::Other);
    }

    #[test]
    fn documents_admits_every_page_kind_and_nothing_else() {
        for g in [Group::Document, Group::Spreadsheet, Group::Presentation, Group::Pdf, Group::Text] {
            assert!(Find::Documents.admits(g), "{g:?}");
        }
        assert!(!Find::Documents.admits(Group::Picture));
        assert!(Find::Pictures.admits(Group::Picture) && !Find::Pictures.admits(Group::Video));
        for f in Find::ALL {
            assert_eq!(Find::from_key(f.key()), Some(f));
        }
    }
}
