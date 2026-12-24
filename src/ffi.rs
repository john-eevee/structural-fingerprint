//! C ABI for calling the fingerprinting library from Swift or other FFI consumers.
//!
//! The interface is intentionally small: create/cancel/free a cancellation
//! token, fingerprint bytes or a path, produce a streaming JSON manifest, and
//! free manifest buffers. All functions catch panics at the boundary.

use crate::cancel::{CancellationToken, is_cancelled_error};
use crate::formats::Document;
use crate::structural::{Format, Mode};
use std::ffi::{CStr, c_char};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::ptr;

const SF_STATUS_OK: i32 = 0;
const SF_STATUS_CANCELLED: i32 = 1;
const SF_STATUS_INVALID_ARGUMENT: i32 = 2;
const SF_STATUS_INVALID_INPUT: i32 = 3;
const SF_STATUS_IO_ERROR: i32 = 4;
const SF_STATUS_INTERNAL: i32 = 5;

/// Opaque cancellation token handle shared with the Rust implementation.
#[repr(C)]
pub struct SfCancellationToken {
    inner: CancellationToken,
}

/// Options passed to fingerprint and manifest functions.
///
/// `format` and `mode` use the numeric constants in
/// `include/structural_fingerprint.h`. Pointer fields are nullable; pointer
/// and length pairs must describe memory that remains valid for the call.
#[repr(C)]
pub struct SfOptions {
    /// Artifact format identifier.
    pub format: i32,
    /// Structural equivalence mode identifier.
    pub mode: i32,
    /// Optional cancellation token handle.
    pub cancel_token: *const SfCancellationToken,
    /// Optional FASTA reference bytes for CRAM files.
    pub reference_fasta: *const u8,
    /// Byte length of `reference_fasta`; zero means no reference.
    pub reference_fasta_len: usize,
}

/// Owned byte buffer returned by manifest functions.
///
/// Pass the returned value to `sf_buffer_free` when finished.
#[repr(C)]
pub struct SfBuffer {
    /// Heap-allocated bytes; null on error or empty output.
    pub data: *mut u8,
    /// Byte length of `data`.
    pub len: usize,
}

struct FfiError {
    status: i32,
    message: String,
}

impl FfiError {
    fn invalid_argument(message: impl Into<String>) -> Self {
        Self {
            status: SF_STATUS_INVALID_ARGUMENT,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: SF_STATUS_INTERNAL,
            message: message.into(),
        }
    }

    fn from_io(error: &io::Error) -> Self {
        let status = if is_cancelled_error(error) {
            SF_STATUS_CANCELLED
        } else {
            match error.kind() {
                io::ErrorKind::InvalidInput => SF_STATUS_INVALID_ARGUMENT,
                io::ErrorKind::InvalidData => SF_STATUS_INVALID_INPUT,
                _ => SF_STATUS_IO_ERROR,
            }
        };
        Self {
            status,
            message: error.to_string(),
        }
    }
}

struct ParsedOptions {
    format: Format,
    mode: Mode,
    token: Option<CancellationToken>,
    reference: Option<Vec<u8>>,
}

fn run<T>(
    error_buffer: *mut c_char,
    error_buffer_len: usize,
    operation: impl FnOnce() -> Result<T, FfiError>,
) -> Result<T, i32> {
    match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => {
            unsafe { write_error(error_buffer, error_buffer_len, &error.message) };
            Err(error.status)
        }
        Err(_) => {
            unsafe { write_error(error_buffer, error_buffer_len, "internal panic") };
            Err(SF_STATUS_INTERNAL)
        }
    }
}

unsafe fn write_error(buffer: *mut c_char, len: usize, message: &str) {
    if buffer.is_null() || len == 0 {
        return;
    }
    let output = unsafe { std::slice::from_raw_parts_mut(buffer.cast::<u8>(), len) };
    let bytes = message.as_bytes();
    let count = bytes.len().min(len - 1);
    output[..count].copy_from_slice(&bytes[..count]);
    output[count] = 0;
}

unsafe fn read_bytes<'a>(data: *const u8, len: usize) -> Result<&'a [u8], FfiError> {
    if len == 0 {
        return Ok(&[]);
    }
    if data.is_null() {
        return Err(FfiError::invalid_argument("data pointer is null"));
    }
    Ok(unsafe { std::slice::from_raw_parts(data, len) })
}

fn parse_format(value: i32) -> Result<Format, FfiError> {
    match value {
        0 => Ok(Format::Fasta),
        1 => Ok(Format::Json),
        2 => Ok(Format::Fastq),
        3 => Ok(Format::Csv),
        4 => Ok(Format::Tsv),
        5 => Ok(Format::JsonLines),
        6 => Ok(Format::Toml),
        7 => Ok(Format::Bed),
        8 => Ok(Format::Gff3),
        9 => Ok(Format::Gtf),
        10 => Ok(Format::Vcf),
        11 => Ok(Format::Bcf),
        12 => Ok(Format::Npy),
        13 => Ok(Format::Npz),
        14 => Ok(Format::Yaml),
        15 => Ok(Format::Xml),
        16 => Ok(Format::GraphMl),
        17 => Ok(Format::Newick),
        18 => Ok(Format::MatrixMarket),
        19 => Ok(Format::Sqlite),
        20 => Ok(Format::Tar),
        21 => Ok(Format::Zip),
        22 => Ok(Format::Arrow),
        23 => Ok(Format::Parquet),
        24 => Ok(Format::Hdf5),
        25 => Ok(Format::Netcdf),
        26 => Ok(Format::Sam),
        27 => Ok(Format::Bam),
        28 => Ok(Format::Cram),
        29 => Ok(Format::Genbank),
        30 => Ok(Format::Embl),
        _ => Err(FfiError::invalid_argument(format!(
            "unknown format identifier {value}"
        ))),
    }
}

fn parse_mode(value: i32) -> Result<Mode, FfiError> {
    match value {
        0 => Ok(Mode::Structural),
        1 => Ok(Mode::OrderIndependent),
        2 => Ok(Mode::SequenceMultiset),
        3 => Ok(Mode::ReadMultiset),
        _ => Err(FfiError::invalid_argument(format!(
            "unknown mode identifier {value}"
        ))),
    }
}

unsafe fn parse_options(options: *const SfOptions) -> Result<ParsedOptions, FfiError> {
    let options = unsafe { options.as_ref() }
        .ok_or_else(|| FfiError::invalid_argument("options pointer is null"))?;
    let format = parse_format(options.format)?;
    let mode = parse_mode(options.mode)?;
    let token = unsafe { options.cancel_token.as_ref() }.map(|token| token.inner.clone());
    let reference = if options.reference_fasta_len == 0 {
        None
    } else {
        if options.reference_fasta.is_null() {
            return Err(FfiError::invalid_argument(
                "reference_fasta pointer is null with nonzero length",
            ));
        }
        Some(
            unsafe {
                std::slice::from_raw_parts(options.reference_fasta, options.reference_fasta_len)
            }
            .to_vec(),
        )
    };
    Ok(ParsedOptions {
        format,
        mode,
        token,
        reference,
    })
}

fn configure_document(mut document: Document, options: &ParsedOptions) -> Document {
    if let Some(token) = &options.token {
        document = document.with_cancellation_token(token.clone());
    }
    if let Some(reference) = &options.reference {
        document = document.with_reference_fasta(reference);
    }
    document
}

unsafe fn parse_path(path: *const c_char) -> Result<PathBuf, FfiError> {
    if path.is_null() {
        return Err(FfiError::invalid_argument("path pointer is null"));
    }
    let text = unsafe { CStr::from_ptr(path) }
        .to_str()
        .map_err(|_| FfiError::invalid_argument("path is not valid UTF-8"))?;
    Ok(Path::new(text).to_path_buf())
}

fn fingerprint_bytes_inner(data: &[u8], options: &ParsedOptions) -> Result<Vec<u8>, FfiError> {
    let document = configure_document(
        Document::from_bytes(options.format, data).with_mode(options.mode),
        options,
    );
    document
        .structural_digest()
        .map_err(|error| FfiError::from_io(&error))
}

fn fingerprint_path_inner(path: &Path, options: &ParsedOptions) -> Result<Vec<u8>, FfiError> {
    let document = configure_document(
        Document::from_path(options.format, path).with_mode(options.mode),
        options,
    );
    document
        .structural_digest()
        .map_err(|error| FfiError::from_io(&error))
}

fn write_digest(digest: &[u8], output: *mut u8) -> Result<(), FfiError> {
    if output.is_null() {
        return Err(FfiError::invalid_argument("out_digest pointer is null"));
    }
    if digest.len() != 32 {
        return Err(FfiError::internal("unexpected digest length"));
    }
    unsafe { ptr::copy_nonoverlapping(digest.as_ptr(), output, 32) };
    Ok(())
}

fn buffer_from_vec(bytes: Vec<u8>) -> SfBuffer {
    if bytes.is_empty() {
        return SfBuffer {
            data: ptr::null_mut(),
            len: 0,
        };
    }
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    let data = Box::into_raw(boxed).cast::<u8>();
    SfBuffer { data, len }
}

/// Create a cancellation token handle. Free it with `sf_cancel_token_free`.
#[unsafe(no_mangle)]
pub extern "C" fn sf_cancel_token_new() -> *mut SfCancellationToken {
    Box::into_raw(Box::new(SfCancellationToken {
        inner: CancellationToken::new(),
    }))
}

/// Request cancellation on a token handle. Passing null is a no-op.
///
/// # Safety
/// `token` must be null or a live handle returned by `sf_cancel_token_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_cancel_token_cancel(token: *const SfCancellationToken) {
    if let Some(token) = unsafe { token.as_ref() } {
        token.inner.cancel();
    }
}

/// Return 1 when cancellation has been requested, otherwise 0.
///
/// A null handle returns 0.
///
/// # Safety
/// `token` must be null or a live handle returned by `sf_cancel_token_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_cancel_token_is_cancelled(token: *const SfCancellationToken) -> i32 {
    unsafe { token.as_ref() }
        .is_some_and(|token| token.inner.is_cancelled())
        .into()
}

/// Free a cancellation token handle. Passing null is a no-op.
///
/// # Safety
/// `token` must be null or a live handle returned by `sf_cancel_token_new`
/// that is no longer in use by another call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_cancel_token_free(token: *mut SfCancellationToken) {
    if !token.is_null() {
        unsafe { drop(Box::from_raw(token)) };
    }
}

/// Fingerprint in-memory bytes and write the 32-byte digest to `out_digest`.
///
/// Returns one of the `SF_STATUS_*` values. If `error_buf` is non-null and
/// `error_buf_len > 0`, an error message is written as a NUL-terminated string.
///
/// # Safety
/// `data` must be valid for `data_len` bytes unless it is null with
/// `data_len == 0`. `options` must point to a valid `SfOptions`.
/// `out_digest` must point to a writable 32-byte buffer. `error_buf` must be
/// null or valid for writes of `error_buf_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_fingerprint_bytes(
    data: *const u8,
    data_len: usize,
    options: *const SfOptions,
    out_digest: *mut u8,
    error_buf: *mut c_char,
    error_buf_len: usize,
) -> i32 {
    let result = run(error_buf, error_buf_len, || {
        if out_digest.is_null() {
            return Err(FfiError::invalid_argument("out_digest pointer is null"));
        }
        let data = unsafe { read_bytes(data, data_len) }?;
        let options = unsafe { parse_options(options) }?;
        let digest = fingerprint_bytes_inner(data, &options)?;
        write_digest(&digest, out_digest)
    });
    result.map_or_else(|status| status, |()| SF_STATUS_OK)
}

/// Fingerprint a UTF-8 path and write the 32-byte digest to `out_digest`.
///
/// Returns one of the `SF_STATUS_*` values. If `error_buf` is non-null and
/// `error_buf_len > 0`, an error message is written as a NUL-terminated string.
///
/// # Safety
/// `path` must be a valid NUL-terminated UTF-8 C string. `options` must point
/// to a valid `SfOptions`. `out_digest` must point to a writable 32-byte
/// buffer. `error_buf` must be null or valid for writes of `error_buf_len`
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_fingerprint_path(
    path: *const c_char,
    options: *const SfOptions,
    out_digest: *mut u8,
    error_buf: *mut c_char,
    error_buf_len: usize,
) -> i32 {
    let result = run(error_buf, error_buf_len, || {
        if out_digest.is_null() {
            return Err(FfiError::invalid_argument("out_digest pointer is null"));
        }
        let path = unsafe { parse_path(path) }?;
        let options = unsafe { parse_options(options) }?;
        let digest = fingerprint_path_inner(&path, &options)?;
        write_digest(&digest, out_digest)
    });
    result.map_or_else(|status| status, |()| SF_STATUS_OK)
}

/// Produce the streaming JSON manifest for in-memory bytes.
///
/// On success `out_manifest` receives an owned buffer that must be released
/// with `sf_buffer_free`. On error `out_manifest` is set to `{NULL, 0}`.
///
/// # Safety
/// `data` must be valid for `data_len` bytes unless it is null with
/// `data_len == 0`. `options` must point to a valid `SfOptions`.
/// `out_manifest` must point to a writable `SfBuffer`. `error_buf` must be
/// null or valid for writes of `error_buf_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_manifest_bytes(
    data: *const u8,
    data_len: usize,
    options: *const SfOptions,
    out_manifest: *mut SfBuffer,
    error_buf: *mut c_char,
    error_buf_len: usize,
) -> i32 {
    let result = run(error_buf, error_buf_len, || {
        let out = unsafe { out_manifest.as_mut() }
            .ok_or_else(|| FfiError::invalid_argument("out_manifest pointer is null"))?;
        out.data = ptr::null_mut();
        out.len = 0;
        let data = unsafe { read_bytes(data, data_len) }?;
        let options = unsafe { parse_options(options) }?;
        let document = configure_document(
            Document::from_bytes(options.format, data).with_mode(options.mode),
            &options,
        );
        let indexed = document
            .structural_indexed()
            .map_err(|error| FfiError::from_io(&error))?;
        let mut encoded = Vec::new();
        indexed
            .write(&mut encoded)
            .map_err(|error| FfiError::from_io(&error))?;
        *out = buffer_from_vec(encoded);
        Ok(())
    });
    result.map_or_else(|status| status, |()| SF_STATUS_OK)
}

/// Produce the streaming JSON manifest for a UTF-8 path.
///
/// On success `out_manifest` receives an owned buffer that must be released
/// with `sf_buffer_free`. On error `out_manifest` is set to `{NULL, 0}`.
///
/// # Safety
/// `path` must be a valid NUL-terminated UTF-8 C string. `options` must point
/// to a valid `SfOptions`. `out_manifest` must point to a writable `SfBuffer`.
/// `error_buf` must be null or valid for writes of `error_buf_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_manifest_path(
    path: *const c_char,
    options: *const SfOptions,
    out_manifest: *mut SfBuffer,
    error_buf: *mut c_char,
    error_buf_len: usize,
) -> i32 {
    let result = run(error_buf, error_buf_len, || {
        let out = unsafe { out_manifest.as_mut() }
            .ok_or_else(|| FfiError::invalid_argument("out_manifest pointer is null"))?;
        out.data = ptr::null_mut();
        out.len = 0;
        let path = unsafe { parse_path(path) }?;
        let options = unsafe { parse_options(options) }?;
        let document = configure_document(
            Document::from_path(options.format, &path).with_mode(options.mode),
            &options,
        );
        let indexed = document
            .structural_indexed()
            .map_err(|error| FfiError::from_io(&error))?;
        let mut encoded = Vec::new();
        indexed
            .write(&mut encoded)
            .map_err(|error| FfiError::from_io(&error))?;
        *out = buffer_from_vec(encoded);
        Ok(())
    });
    result.map_or_else(|status| status, |()| SF_STATUS_OK)
}

/// Free a buffer returned by `sf_manifest_bytes` or `sf_manifest_path`.
///
/// Passing a buffer with a null `data` pointer is a no-op.
///
/// # Safety
/// `buffer` must be a buffer returned by a manifest function and must not be
/// freed more than once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sf_buffer_free(buffer: SfBuffer) {
    if buffer.data.is_null() || buffer.len == 0 {
        return;
    }
    let raw = ptr::slice_from_raw_parts_mut(buffer.data, buffer.len);
    unsafe { drop(Box::from_raw(raw)) };
}
