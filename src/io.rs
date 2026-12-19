//! High-throughput file I/O and shared worker pool.
//!
//! Workers normally read into reusable buffers just before parsing. Discovery
//! caches the few sources it inspects so extraction uses the same bytes.
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rayon::prelude::*;

/// Shared Rayon worker pool sized to the host's hardware concurrency.
pub fn pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism().ok()?.get();
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .ok()
    })
    .as_ref()
}

#[derive(Default)]
pub struct Sources {
    discovered: Vec<OnceLock<Result<String, String>>>,
    #[cfg(target_os = "linux")]
    direct: bool,
}

impl Sources {
    pub fn new(count: usize) -> Self {
        Self {
            discovered: (0..count).map(|_| OnceLock::new()).collect(),
            #[cfg(target_os = "linux")]
            direct: count >= 32 && std::env::var_os("SMELLA_IO_IOPOLL").is_some(),
        }
    }

    pub fn discover(&self, file: usize, path: &Path) -> Option<&str> {
        self.discovered[file]
            .get_or_init(|| {
                let bytes = fs::read(path).map_err(|e| e.to_string())?;
                String::from_utf8(bytes).map_err(|e| e.to_string())
            })
            .as_deref()
            .ok()
    }

    pub fn read<'a>(
        &'a self,
        file: usize,
        path: &Path,
        buf: &'a mut Vec<u8>,
    ) -> Result<&'a str, String> {
        if let Some(cached) = self.discovered[file].get() {
            return cached.as_deref().map_err(Clone::clone);
        }
        #[cfg(target_os = "linux")]
        if self.direct
            && let Some(range) = read_direct(path, buf)
        {
            return std::str::from_utf8(&buf[range]).map_err(|e| e.to_string());
        }
        buf.clear();
        fs::File::open(path)
            .and_then(|mut f| f.read_to_end(buf))
            .map_err(|e| e.to_string())?;
        std::str::from_utf8(buf).map_err(|e| e.to_string())
    }
}

/// Request polled direct I/O synchronously in the parsing worker. The buffer
/// is safe to reuse when preadv2 returns. Unsupported or short reads fall back
/// to the ordinary reader for this file.
#[cfg(target_os = "linux")]
fn read_direct(path: &Path, buf: &mut Vec<u8>) -> Option<std::ops::Range<usize>> {
    use rustix::fs::{Mode, OFlags, open};
    use rustix::io::{ReadWriteFlags, preadv2};
    use std::io::IoSliceMut;

    const ALIGN: usize = 4096;
    let file = open(
        path,
        OFlags::RDONLY | OFlags::DIRECT | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let file = fs::File::from(file);
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let padded = len.checked_next_multiple_of(ALIGN)?;
    buf.resize(padded.checked_add(ALIGN - 1)?, 0);
    let start = buf.as_ptr().align_offset(ALIGN);
    let mut slices = [IoSliceMut::new(&mut buf[start..start + padded])];
    let n = preadv2(&file, &mut slices, 0, ReadWriteFlags::HIPRI).ok()?;
    (n == len).then_some(start..start + n)
}

/// Read raw bytes for a batch of absolute paths in parallel.
pub fn read_bytes_batch(paths: &[PathBuf]) -> Vec<io::Result<Vec<u8>>> {
    if paths.len() >= 16
        && let Some(pool) = pool()
    {
        pool.install(|| paths.par_iter().map(fs::read).collect())
    } else {
        paths.iter().map(fs::read).collect()
    }
}
