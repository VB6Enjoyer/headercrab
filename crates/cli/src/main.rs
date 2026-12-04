//! `headercrab`: read and edit JPG/MP4 metadata from the command line.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use headercrab_core::{Metadata, MetadataBackend, MetadataPatch, Result, WriteOptions};

#[derive(Parser)]
#[command(name = "headercrab", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show the metadata of one or more files
    Get {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Change metadata. Fields you don't mention are left alone; an empty
    /// value ("") clears a field, and --rating 0 clears the rating.
    Set {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        edits: Edits,
        #[command(flatten)]
        write: WriteArgs,
    },
    /// Copy every field from one file onto others
    Copy {
        /// The file to copy metadata from
        from: PathBuf,
        /// The files to copy it onto
        #[arg(required = true)]
        to: Vec<PathBuf>,
        #[command(flatten)]
        write: WriteArgs,
    },
}

#[derive(Args)]
struct Edits {
    #[arg(long)]
    title: Option<String>,
    /// "Asunto" in Spanish Windows
    #[arg(long)]
    subject: Option<String>,
    /// Comments; use \n in the text for a line break
    #[arg(long)]
    comment: Option<String>,
    /// 1–5 stars, or 0 to clear
    #[arg(long, value_parser = clap::value_parser!(u8).range(0..=5))]
    rating: Option<u8>,
    /// Replace all authors, separated by ';'
    #[arg(long)]
    authors: Option<String>,
    /// Replace all tags, separated by ';', in the order given
    #[arg(long)]
    tags: Option<String>,
    /// Add a tag at the end (repeatable)
    #[arg(long = "add-tag", value_name = "TAG")]
    add_tags: Vec<String>,
    /// Remove a tag, ignoring case (repeatable)
    #[arg(long = "remove-tag", value_name = "TAG")]
    remove_tags: Vec<String>,
}

impl Edits {
    fn into_patch(self) -> MetadataPatch {
        MetadataPatch {
            title: self.title,
            subject: self.subject,
            comment: self.comment.map(|c| c.replace("\\n", "\n")),
            rating: self.rating,
            authors: self.authors.map(|a| vec![a]),
            tags: self.tags.map(|t| vec![t]),
            add_tags: self.add_tags,
            remove_tags: self.remove_tags,
            ..Default::default()
        }
    }
}

#[derive(Args)]
struct WriteArgs {
    /// Show what would change without writing anything
    #[arg(long)]
    dry_run: bool,
    /// Keep a copy of the original file next to it (<name>.headercrab-bak)
    #[arg(long)]
    backup: bool,
    /// Keep the file's "Date modified" unchanged
    #[arg(long)]
    keep_date: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let backend = match open_backend() {
        Ok(b) => b,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let ok = match cli.command {
        Command::Get { files } => for_each(&files, |f| {
            let metadata = backend.read(f)?;
            print_metadata(f, &metadata);
            Ok(())
        }),
        Command::Set {
            files,
            edits,
            write,
        } => {
            let patch = edits.into_patch();
            if patch.is_empty() {
                eprintln!("error: nothing to change; see `headercrab set --help`");
                return ExitCode::FAILURE;
            }
            for_each(&files, |f| edit(&*backend, f, &patch, &write))
        }
        Command::Copy { from, to, write } => match backend.read(&from) {
            Ok(source) => {
                let patch = MetadataPatch::from_metadata(&source);
                for_each(&to, |f| edit(&*backend, f, &patch, &write))
            }
            Err(err) => {
                eprintln!("error: {err}");
                false
            }
        },
    };

    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(windows)]
fn open_backend() -> Result<Box<dyn MetadataBackend>> {
    Ok(Box::new(headercrab_backend_windows::WindowsBackend::new()?))
}

#[cfg(not(windows))]
fn open_backend() -> Result<Box<dyn MetadataBackend>> {
    Err(headercrab_core::Error::Backend(
        "this platform isn't supported yet (Linux support is planned)".into(),
    ))
}

/// Runs `action` on every file, reporting errors without stopping.
/// Returns false if any file failed.
fn for_each(files: &[PathBuf], mut action: impl FnMut(&Path) -> Result<()>) -> bool {
    let mut ok = true;
    for file in files {
        if let Err(err) = action(file) {
            eprintln!("error: {err}");
            ok = false;
        }
    }
    ok
}

fn edit(
    backend: &dyn MetadataBackend,
    file: &Path,
    patch: &MetadataPatch,
    options: &WriteArgs,
) -> Result<()> {
    let mut metadata = backend.read(file)?;
    let changed = metadata.apply(patch)?;
    if changed.is_empty() {
        println!("{}: already up to date", file.display());
        return Ok(());
    }

    let names: Vec<String> = changed.iter().map(|f| f.to_string()).collect();
    if options.dry_run {
        println!("{}: would change {}", file.display(), names.join(", "));
        print_metadata(file, &metadata);
        return Ok(());
    }

    if options.backup {
        backup(file)?;
    }
    let write_options = WriteOptions {
        keep_modified_date: options.keep_date,
    };
    backend.write(file, &metadata, &changed, &write_options)?;
    println!("{}: changed {}", file.display(), names.join(", "));
    Ok(())
}

/// Copies the file to `<name>.headercrab-bak` unless a backup already
/// exists, so the backup is always the oldest version.
fn backup(file: &Path) -> Result<()> {
    let mut name = file.as_os_str().to_owned();
    name.push(".headercrab-bak");
    let backup = PathBuf::from(name);
    if !backup.exists() {
        std::fs::copy(file, &backup)?;
    }
    Ok(())
}

fn print_metadata(file: &Path, m: &Metadata) {
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    let stars = if m.rating == 0 {
        String::new()
    } else {
        format!(
            "{}{} ({})",
            "★".repeat(m.rating.into()),
            "☆".repeat((5 - m.rating).into()),
            m.rating
        )
    };

    println!("{}", file.display());
    println!("  Title:    {}", text(&m.title));
    println!("  Subject:  {}", text(&m.subject));
    println!("  Rating:   {stars}");
    println!("  Tags:     {}", m.tags.join("; "));
    println!("  Authors:  {}", m.authors.join("; "));
    match &m.comment {
        Some(c) => println!("  Comments: {}", c.replace('\n', "\n            ")),
        None => println!("  Comments:"),
    }
}
