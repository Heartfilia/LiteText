//! Bounded, read-only disk snapshots for background external-file comparisons.
//! No application state is captured or changed; callers decide whether to publish
//! the result and can revalidate its stamp before doing so.
use crate::{linkage::ReadStamp, recovery::Encoding};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const MAX_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_LINES: usize = 50_000;
const CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug)]
pub(crate) enum DiskContent {
    Text(String),
    Summary { bytes: u64, reason: String },
}

#[derive(Debug)]
pub(crate) struct DiskSnapshot {
    pub content: DiskContent,
    pub stamp: ReadStamp,
}

/// Read only regular files, retaining a stable handle and checking that the path
/// still names that same version. Size limits cover encoded disk bytes and decoded
/// UTF-8 text; line limits include an empty logical line after a final LF.
/// Unknown/lossy encodings are deliberately not guessed or decoded with replacement.
pub(crate) fn read(
    path: &Path,
    encoding: Encoding,
    cancel: &AtomicBool,
) -> io::Result<DiskSnapshot> {
    read_inner(path, encoding, cancel, |_| {})
}

// These checkpoints also make races and cancellation deterministic in unit tests
// without sleeps, global hooks, UI dependencies, or worker-owned writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opened,
    Chunk,
    BeforeDecode,
    AfterDecode,
}

fn read_inner(
    path: &Path,
    encoding: Encoding,
    cancel: &AtomicBool,
    mut checkpoint: impl FnMut(Stage),
) -> io::Result<DiskSnapshot> {
    cancelled(cancel)?;
    // Avoid opening ordinary directories/devices/FIFOs at all. The handle's
    // metadata below remains authoritative if the path changes during open.
    if !std::fs::metadata(path)?.is_file() {
        return Err(not_regular());
    }
    cancelled(cancel)?;
    let mut source = File::open(path)?;
    let before = ReadStamp::file(&source)?;
    let metadata = source.metadata()?;
    if !metadata.is_file() {
        return Err(not_regular());
    }
    // Bracket the separately obtained size metadata with the same stamp, too.
    validate(&source, path, &before)?;
    checkpoint(Stage::Opened);
    cancelled(cancel)?;

    let content = if metadata.len() > MAX_BYTES as u64 {
        // In particular, do not allocate or read file contents for large files.
        summary(metadata.len(), "File exceeds 2 MiB / 文件超过 2 MiB")
    } else if encoding == Encoding::Lossy {
        summary(
            metadata.len(),
            "Unsupported unknown/lossy encoding / 不支持未知或有损编码",
        )
    } else {
        // A concurrently growing file cannot turn this into an unbounded read.
        let mut bounded = (&mut source).take((MAX_BYTES + 1) as u64);
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        let mut chunk = [0; CHUNK_BYTES];
        loop {
            cancelled(cancel)?;
            let count = bounded.read(&mut chunk)?;
            checkpoint(Stage::Chunk);
            cancelled(cancel)?;
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..count]);
        }
        // A byte count inconsistent with the opened metadata cannot represent a
        // stable snapshot, including a file that grew past the byte limit.
        if bytes.len() as u64 != metadata.len() {
            return Err(crate::linkage::changed_during_load());
        }
        validate(&source, path, &before)?;
        checkpoint(Stage::BeforeDecode);
        cancelled(cancel)?;
        // Explicit decoding honors BOMs and lossless legacy round-trip rules.
        // Never fall back to Encoding::decode's potentially lossy text.
        let decoded = encoding.decode_explicit(&bytes);
        checkpoint(Stage::AfterDecode);
        cancelled(cancel)?;
        match decoded {
            Err(_) => summary(
                metadata.len(),
                &format!(
                    "Invalid or mismatched {} encoding / {} 编码无效或不匹配",
                    encoding.name(),
                    encoding.name()
                ),
            ),
            Ok(text) if text.len() > MAX_BYTES => summary(
                metadata.len(),
                "Decoded text exceeds 2 MiB / 解码后文本超过 2 MiB",
            ),
            Ok(text) if text.contains('\0') => summary(
                metadata.len(),
                "Binary content (decoded NUL) / 二进制内容（解码后含空字符）",
            ),
            Ok(text)
                if text
                    .bytes()
                    .filter(|&byte| byte == b'\n')
                    .take(MAX_LINES)
                    .count()
                    >= MAX_LINES =>
            {
                summary(
                    metadata.len(),
                    "File exceeds 50,000 lines / 文件超过 50,000 行",
                )
            }
            Ok(text) => DiskContent::Text(text),
        }
    };
    // Also validate summary paths and changes occurring during decode/analysis.
    cancelled(cancel)?;
    validate(&source, path, &before)?;
    cancelled(cancel)?;
    Ok(DiskSnapshot {
        content,
        stamp: before,
    })
}

fn summary(bytes: u64, reason: &str) -> DiskContent {
    DiskContent::Summary {
        bytes,
        reason: reason.to_owned(),
    }
}

fn cancelled(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Disk comparison cancelled / 已取消磁盘对比",
        ))
    } else {
        Ok(())
    }
}

fn not_regular() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Not a regular file / 不是普通文件",
    )
}

fn validate(source: &File, path: &Path, expected: &ReadStamp) -> io::Result<()> {
    if &ReadStamp::file(source)? != expected
        || ReadStamp::path(path).ok().as_ref() != Some(expected)
    {
        Err(crate::linkage::changed_during_load())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(bytes).unwrap();
        file
    }

    fn snapshot(path: &Path, encoding: Encoding) -> DiskSnapshot {
        read(path, encoding, &AtomicBool::new(false)).unwrap()
    }

    fn assert_text(snapshot: DiskSnapshot, expected: &str) {
        match snapshot.content {
            DiskContent::Text(text) => assert_eq!(text, expected),
            other => panic!("Expected text, got {other:?}"),
        }
    }

    fn assert_summary(snapshot: DiskSnapshot, expected_bytes: usize, reason_part: &str) {
        match snapshot.content {
            DiskContent::Summary { bytes, reason } => {
                assert_eq!(bytes, expected_bytes as u64);
                assert!(reason.contains(reason_part), "{reason}");
                assert!(
                    reason
                        .chars()
                        .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
                );
            }
            other => panic!("Expected summary, got {other:?}"),
        }
    }

    #[test]
    fn empty_and_small_files_have_stable_path_stamps_and_are_not_modified() {
        for bytes in [b"".as_slice(), b"one\r\ntwo\n"] {
            let file = fixture(bytes);
            let before = ReadStamp::path(file.path()).unwrap();
            let result = snapshot(file.path(), Encoding::Utf8);
            assert_eq!(result.stamp, before);
            assert_eq!(result.stamp, ReadStamp::file(file.as_file()).unwrap());
            assert_text(result, std::str::from_utf8(bytes).unwrap());
            assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
            assert_eq!(ReadStamp::path(file.path()).unwrap(), before);
        }
    }

    #[test]
    fn exact_byte_bound_is_text_and_larger_metadata_skips_content_reads() {
        let file = fixture(&vec![b'a'; MAX_BYTES]);
        let result = snapshot(file.path(), Encoding::Utf8);
        match result.content {
            DiskContent::Text(text) => assert_eq!(text.len(), MAX_BYTES),
            other => panic!("Expected text at exact bound, got {other:?}"),
        }
        file.as_file().set_len(MAX_BYTES as u64 + 1).unwrap();
        let result = read_inner(
            file.path(),
            Encoding::Utf8,
            &AtomicBool::new(false),
            |stage| {
                assert_eq!(
                    stage,
                    Stage::Opened,
                    "Large files must not read/decode content"
                );
            },
        )
        .unwrap();
        assert_summary(result, MAX_BYTES + 1, "2 MiB");
        assert_eq!(
            std::fs::metadata(file.path()).unwrap().len(),
            MAX_BYTES as u64 + 1
        );
    }

    #[test]
    fn decoded_utf8_byte_bound_handles_legacy_expansion() {
        let bytes = vec![0xe9; MAX_BYTES / 2];
        let file = fixture(&bytes);
        assert_text(
            snapshot(file.path(), Encoding::Windows1252),
            &"é".repeat(MAX_BYTES / 2),
        );
        let bytes = vec![0xe9; MAX_BYTES / 2 + 1];
        let file = fixture(&bytes);
        let before = ReadStamp::path(file.path()).unwrap();
        let result = snapshot(file.path(), Encoding::Windows1252);
        assert_eq!(result.stamp, before);
        assert_summary(result, bytes.len(), "Decoded text exceeds 2 MiB");
        assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
        assert_eq!(ReadStamp::path(file.path()).unwrap(), before);
    }

    #[test]
    fn logical_line_bound_includes_trailing_empty_line() {
        let exact = "a\r\n".repeat(MAX_LINES - 1);
        let file = fixture(exact.as_bytes());
        assert_text(snapshot(file.path(), Encoding::Utf8), &exact);
        let over = "\n".repeat(MAX_LINES);
        let file = fixture(over.as_bytes());
        assert_summary(snapshot(file.path(), Encoding::Utf8), over.len(), "50,000");
    }

    #[test]
    fn all_supported_encodings_use_existing_lossless_rules() {
        for encoding in Encoding::CHOICES {
            let text = match encoding {
                Encoding::Windows1252 => "café €\r\n",
                Encoding::ShiftJis => "日本語\r\n",
                _ => "中文 A\r\n",
            };
            let bytes = encoding.encode(text).unwrap();
            let file = fixture(&bytes);
            assert_text(snapshot(file.path(), encoding), text);
            assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
        }
    }

    #[test]
    fn invalid_encoding_and_bom_mismatches_are_summaries_not_replacement_text() {
        let cases: &[(Encoding, &[u8])] = &[
            (Encoding::Utf8, b"\xff"),
            (Encoding::Utf8, b"\xef\xbb\xbftext"),
            (Encoding::Utf8Bom, b"plain"),
            (Encoding::Utf8Bom, b"\xef\xbb\xbf\xff"),
            (Encoding::Utf16Le, b"\xff\xfe\x00\xd8"),
            (Encoding::Utf16Le, b"\xff\xfeA"),
            (Encoding::Utf16Be, b"\xff\xfeA\x00"),
            (Encoding::Gbk, b"\x81"),
            (Encoding::Gb18030, b"\x81"),
            (Encoding::Big5, b"\x81"),
            (Encoding::ShiftJis, b"\x81"),
        ];
        for &(encoding, bytes) in cases {
            let file = fixture(bytes);
            assert_summary(snapshot(file.path(), encoding), bytes.len(), "Invalid");
            assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
        }
    }

    #[test]
    fn lossy_encoding_is_unsupported_even_when_disk_bytes_are_valid_utf8() {
        for bytes in [b"plain".as_slice(), b"\xff"] {
            let file = fixture(bytes);
            let result = read_inner(
                file.path(),
                Encoding::Lossy,
                &AtomicBool::new(false),
                |stage| {
                    assert_eq!(
                        stage,
                        Stage::Opened,
                        "Lossy encoding must not read/decode content"
                    );
                },
            )
            .unwrap();
            assert_summary(result, bytes.len(), "Unsupported");
        }
    }

    #[test]
    fn nul_detection_runs_after_decoding_for_utf16_and_legacy_text() {
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Gbk,
        ] {
            let plain = encoding.encode("ASCII text").unwrap();
            let file = fixture(&plain);
            assert_text(snapshot(file.path(), encoding), "ASCII text");
            let binary = encoding.encode("text\0tail").unwrap();
            let file = fixture(&binary);
            assert_summary(snapshot(file.path(), encoding), binary.len(), "Binary");
        }
    }

    #[test]
    fn cancellation_is_interrupted_before_open_after_chunks_and_around_decode() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(
            read(&missing, Encoding::Utf8, &AtomicBool::new(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        let file = fixture(&vec![b'x'; CHUNK_BYTES + 1]);
        let original = ReadStamp::path(file.path()).unwrap();
        for target in [
            Stage::Opened,
            Stage::Chunk,
            Stage::BeforeDecode,
            Stage::AfterDecode,
        ] {
            let cancel = AtomicBool::new(false);
            let result = read_inner(file.path(), Encoding::Utf8, &cancel, |stage| {
                if stage == target {
                    cancel.store(true, Ordering::Relaxed);
                }
            });
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
            assert_eq!(ReadStamp::path(file.path()).unwrap(), original);
        }
    }

    #[test]
    fn missing_and_non_regular_files_return_io_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read(
                &dir.path().join("missing"),
                Encoding::Utf8,
                &AtomicBool::new(false)
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            read(dir.path(), Encoding::Utf8, &AtomicBool::new(false))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_returns_permission_denied_when_permissions_are_enforced() {
        use std::os::unix::fs::PermissionsExt;
        let file = fixture(b"private");
        let original = std::fs::metadata(file.path()).unwrap().permissions();
        std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o0)).unwrap();
        // Root/test environments can bypass mode bits; only assert when the OS
        // actually denies opening the fixture.
        let denied = File::open(file.path()).is_err();
        let result = read(file.path(), Encoding::Utf8, &AtomicBool::new(false));
        std::fs::set_permissions(file.path(), original).unwrap();
        if denied {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        }
        assert_eq!(std::fs::read(file.path()).unwrap(), b"private");
    }

    #[test]
    fn replacement_and_removal_after_decode_discard_text_and_summary() {
        for bytes in [b"original".as_slice(), b"binary\0"] {
            for remove in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("disk.txt");
                std::fs::write(&path, bytes).unwrap();
                let original = ReadStamp::path(&path).unwrap();
                let result = read_inner(&path, Encoding::Utf8, &AtomicBool::new(false), |stage| {
                    if stage == Stage::AfterDecode {
                        std::fs::remove_file(&path).unwrap();
                        if !remove {
                            std::fs::write(&path, bytes).unwrap();
                            assert_ne!(ReadStamp::path(&path).unwrap(), original);
                        }
                    }
                });
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
            }
        }
    }

    #[test]
    fn metadata_only_summary_checks_replacement_before_returning() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.txt");
        File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        let result = read_inner(&path, Encoding::Utf8, &AtomicBool::new(false), |stage| {
            assert_eq!(stage, Stage::Opened);
            std::fs::remove_file(&path).unwrap();
            std::fs::write(&path, b"replacement").unwrap();
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn growing_file_reads_at_most_limit_plus_one_then_rejects_stale_snapshot() {
        let file = fixture(b"start");
        let mut chunks = 0;
        let result = read_inner(
            file.path(),
            Encoding::Utf8,
            &AtomicBool::new(false),
            |stage| match stage {
                Stage::Opened => file.as_file().set_len((MAX_BYTES * 4) as u64).unwrap(),
                Stage::Chunk => chunks += 1,
                _ => panic!("Changed file must not reach decode"),
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        // 2 MiB in full chunks, one sentinel byte, then bounded EOF.
        assert_eq!(chunks, MAX_BYTES / CHUNK_BYTES + 2);
    }
}
