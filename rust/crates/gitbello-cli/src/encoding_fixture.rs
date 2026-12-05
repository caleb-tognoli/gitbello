//! The encodings repository `fixture --encoding` adds: `encoding`, for the
//! smoke test and screenshots of the byte order mark card and rows and of
//! UTF-16 files diffed as text. Its local config turns `core.autocrlf` off,
//! so git compares the files as written.
//!
//! Two commits: the files, then `strings.reg` saved again as UTF-16 LE with
//! the same text (only its encoding changed). The working tree then adds a
//! UTF-8 byte order mark to `Program.cs` (nothing else), removes the one
//! `notes.md` had and edits a line, changes a caption in `app.rc` (UTF-16
//! LE) and saves `setup.ps1` as UTF-16 LE with one line changed.

use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::fixture::Git;

const BOM: &[u8] = b"\xEF\xBB\xBF";

fn utf16le(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn with_bom(text: &str) -> Vec<u8> {
    [BOM, text.as_bytes()].concat()
}

const PROGRAM: &str = "using System;\r\n\r\nclass Program\r\n{\r\n    static void Main()\r\n    {\r\n        Console.WriteLine(\"Hello\");\r\n    }\r\n}\r\n";

const NOTES: &str = "# Notes\n\n- Encodings\n- Byte order marks\n";

fn app_rc(caption: &str) -> String {
    format!(
        "#include \"resource.h\"\r\n\r\nIDD_ABOUT DIALOGEX 0, 0, 240, 120\r\nSTYLE DS_MODALFRAME | WS_POPUP | WS_CAPTION\r\nCAPTION \"{caption}\"\r\nFONT 9, \"Segoe UI\"\r\nBEGIN\r\n    DEFPUSHBUTTON \"OK\", IDOK, 180, 96, 50, 14\r\n    LTEXT \"gitbello\", IDC_STATIC, 12, 12, 200, 10\r\nEND\r\n"
    )
}

fn setup(step: &str) -> String {
    format!("Write-Host 'Setting up'\r\n{step}\r\nWrite-Host 'Done'\r\n")
}

const REG: &str = "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\gitbello]\r\n\"Theme\"=\"dark\"\r\n";

pub fn build(git: &Git<'_>, dir: &Path) -> Result<()> {
    let repo = dir.join("encoding");
    fs::create_dir_all(&repo)?;
    git.run(&repo, &["init", "--quiet", "--initial-branch=main"], None)?;
    git.run(&repo, &["config", "core.autocrlf", "false"], None)?;
    let put = |file: &str, content: &[u8]| fs::write(repo.join(file), content);
    put("Program.cs", PROGRAM.as_bytes())?;
    put("notes.md", &with_bom(NOTES))?;
    put("app.rc", &utf16le(&app_rc("About gitbello")))?;
    put(
        "setup.ps1",
        setup("New-Item -ItemType Directory out").as_bytes(),
    )?;
    put("strings.reg", REG.as_bytes())?;
    git.run(&repo, &["add", "--all"], None)?;
    git.run(
        &repo,
        &["commit", "--quiet", "-F", "-"],
        Some("Add the files"),
    )?;
    put("strings.reg", &utf16le(REG))?;
    git.run(&repo, &["add", "--all"], None)?;
    git.run(
        &repo,
        &["commit", "--quiet", "-F", "-"],
        Some("Save the registry file as UTF-16"),
    )?;

    put("Program.cs", &with_bom(PROGRAM))?;
    put(
        "notes.md",
        NOTES
            .replace("- Encodings", "- Encodings and BOMs")
            .as_bytes(),
    )?;
    put("app.rc", &utf16le(&app_rc("Über gitbello ✓")))?;
    put(
        "setup.ps1",
        &utf16le(&setup("New-Item -ItemType Directory build")),
    )?;
    Ok(())
}
