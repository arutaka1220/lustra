use super::ExportFormat;
use std::{
    fs::{self, Metadata, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(super) struct OutputFile {
    pub(super) path: PathBuf,
    pub(super) metadata: Metadata,
}

pub(super) struct TemporaryOutput {
    pub(super) path: PathBuf,
    identity: (u64, u64),
}

impl TemporaryOutput {
    pub(super) fn new(path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            path,
            identity: file_identity(metadata),
        }
    }
}

impl Drop for TemporaryOutput {
    fn drop(&mut self) {
        remove_if_owned(&self.path, self.identity);
    }
}

pub(super) fn remove_if_owned(path: &Path, identity: (u64, u64)) {
    if fs::symlink_metadata(path)
        .is_ok_and(|file| file.is_file() && file_identity(&file) == identity)
    {
        let _ = fs::remove_file(path);
    }
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<Metadata> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        file.metadata()
    })();
    if result.is_err() {
        let identity = file.metadata().ok().as_ref().map(file_identity);
        drop(file);
        if let Some(identity) = identity {
            remove_if_owned(path, identity);
        }
    }
    result
}

pub(super) fn write_output(
    directory: &Path,
    stem: &str,
    format: ExportFormat,
    bytes: &[u8],
    run_id: &str,
    index: usize,
) -> io::Result<OutputFile> {
    let temporary_path = directory.join(format!(".lustra-export-{run_id}-{index}.tmp"));
    let metadata = write_new(&temporary_path, bytes)?;
    let temporary = TemporaryOutput::new(temporary_path, &metadata);
    let mut can_link = true;
    for number in 1..=10_000 {
        let extra = if number == 1 {
            String::new()
        } else {
            format!("_{number}")
        };
        let path = directory.join(format!("{stem}_framed{extra}.{}", format.extension()));
        if can_link {
            match fs::hard_link(&temporary.path, &path) {
                Ok(()) => return Ok(OutputFile { path, metadata }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error)
                    if [
                        io::ErrorKind::Unsupported,
                        io::ErrorKind::PermissionDenied,
                        io::ErrorKind::CrossesDevices,
                    ]
                    .contains(&error.kind()) =>
                {
                    can_link = false
                }
                Err(error) => return Err(error),
            }
        }

        // Some removable and network volumes cannot create hard links. Use a
        // no-replace create there and remove an incomplete file on write failure.
        match write_new(&path, bytes) {
            Ok(metadata) => return Ok(OutputFile { path, metadata }),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "All numbered output names already exist.",
    ))
}

pub(super) fn remove_output(output: &OutputFile) -> io::Result<()> {
    let current = match fs::symlink_metadata(&output.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !current.is_file()
        || current.len() != output.metadata.len()
        || current.modified().ok() != output.metadata.modified().ok()
        || file_identity(&current) != file_identity(&output.metadata)
    {
        return Err(io::Error::other(
            "The file changed after export and was left in place.",
        ));
    }
    fs::remove_file(&output.path)
}

#[cfg(unix)]
pub(super) fn file_identity(metadata: &Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (metadata.dev(), metadata.ino())
}

#[cfg(not(unix))]
pub(super) fn file_identity(metadata: &Metadata) -> (u64, u64) {
    let created = metadata
        .created()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
    created.map_or((0, 0), |time| {
        (time.as_secs(), u64::from(time.subsec_nanos()))
    })
}

#[cfg(test)]
mod export_file_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct ScratchDirectory(PathBuf);

    impl ScratchDirectory {
        fn new() -> Self {
            let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "lustra-export-output-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for ScratchDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn numbers_conflicting_output_names() {
        let directory = ScratchDirectory::new();
        let existing = directory.0.join("photo_framed.jpg");
        fs::write(&existing, b"existing output").unwrap();
        let output = write_output(
            &directory.0,
            "photo",
            ExportFormat::Jpeg,
            b"rendered bytes",
            "test",
            0,
        )
        .unwrap();
        assert_eq!(output.path.file_name().unwrap(), "photo_framed_2.jpg");
        assert_eq!(fs::read(&existing).unwrap(), b"existing output");
    }

    #[test]
    fn preserves_replaced_files_on_cancel() {
        let directory = ScratchDirectory::new();
        let output = write_output(
            &directory.0,
            "photo",
            ExportFormat::Jpeg,
            b"rendered bytes",
            "test",
            0,
        )
        .unwrap();
        let replacement = directory.0.join("replacement.jpg");
        fs::write(&replacement, b"a different file written by another process").unwrap();
        fs::rename(replacement, &output.path).unwrap();
        assert!(remove_output(&output).is_err());
        assert_eq!(
            fs::read(&output.path).unwrap(),
            b"a different file written by another process"
        );
    }
}
