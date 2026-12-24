//! Tests for the C ABI used by Swift and other FFI callers.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char};
use std::ptr;
use structural_fingerprint::ffi::{
    SfBuffer, SfOptions, sf_buffer_free, sf_cancel_token_cancel, sf_cancel_token_free,
    sf_cancel_token_is_cancelled, sf_cancel_token_new, sf_fingerprint_bytes, sf_fingerprint_path,
    sf_manifest_bytes, sf_manifest_path,
};
use structural_fingerprint::formats::Document;
use structural_fingerprint::structural::{Format, Mode};

const OK: i32 = 0;
const CANCELLED: i32 = 1;
const INVALID_ARGUMENT: i32 = 2;

fn make_options(format: i32, mode: i32) -> SfOptions {
    SfOptions {
        format,
        mode,
        cancel_token: ptr::null(),
        reference_fasta: ptr::null(),
        reference_fasta_len: 0,
    }
}

fn error_text(buffer: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buffer.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn call_bytes(input: &[u8], options: &SfOptions) -> (i32, [u8; 32], String) {
    let mut digest = [0_u8; 32];
    let mut error = [0 as c_char; 256];
    let status = unsafe {
        sf_fingerprint_bytes(
            input.as_ptr(),
            input.len(),
            std::ptr::from_ref(options),
            digest.as_mut_ptr(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    (status, digest, error_text(&error))
}

#[test]
fn digest_matches_rust_api_for_bytes_and_paths() {
    let input = b">a\nACGT\n>b\nTT\n";
    let options = make_options(0, 0);
    let (status, digest, error) = call_bytes(input, &options);
    assert_eq!(status, OK, "{error}");
    let expected = Document::from_bytes(Format::Fasta, input)
        .structural_digest()
        .unwrap();
    assert_eq!(&digest[..], expected.as_slice());

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("input.fasta");
    std::fs::write(&path, input).unwrap();
    let path_text = CString::new(path.to_string_lossy().as_ref()).unwrap();
    let mut path_digest = [0_u8; 32];
    let mut path_error = [0 as c_char; 256];
    let status = unsafe {
        sf_fingerprint_path(
            path_text.as_ptr(),
            &raw const options,
            path_digest.as_mut_ptr(),
            path_error.as_mut_ptr(),
            path_error.len(),
        )
    };
    assert_eq!(status, OK, "{}", error_text(&path_error));
    assert_eq!(path_digest, digest);
}

#[test]
fn mode_and_reference_options_are_forwarded() {
    let input = b">a\nACGT\n>b\nTT\n";
    let mut options = make_options(0, 1);
    let (status, order_independent, error) = call_bytes(input, &options);
    assert_eq!(status, OK, "{error}");
    let expected = Document::from_bytes(Format::Fasta, input)
        .with_mode(Mode::OrderIndependent)
        .structural_digest()
        .unwrap();
    assert_eq!(&order_independent[..], expected.as_slice());

    let cram = include_bytes!("data/formats/sample.cram");
    let reference = include_bytes!("data/formats/reference.fa");
    options = make_options(28, 0);
    options.reference_fasta = reference.as_ptr();
    options.reference_fasta_len = reference.len();
    let (status, digest, error) = call_bytes(cram, &options);
    assert_eq!(status, OK, "{error}");
    let expected = Document::from_bytes(Format::Cram, cram)
        .with_reference_fasta(reference)
        .structural_digest()
        .unwrap();
    assert_eq!(&digest[..], expected.as_slice());
}

#[test]
fn manifests_are_returned_and_freed_by_ffi() {
    let input = b"{\"a\":1,\"b\":[2,3]}";
    let options = make_options(1, 0);
    let mut buffer = SfBuffer {
        data: ptr::null_mut(),
        len: 0,
    };
    let mut error = [0 as c_char; 256];
    let status = unsafe {
        sf_manifest_bytes(
            input.as_ptr(),
            input.len(),
            &raw const options,
            &raw mut buffer,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(status, OK, "{}", error_text(&error));
    assert!(!buffer.data.is_null());
    let manifest = unsafe { std::slice::from_raw_parts(buffer.data, buffer.len) };
    let text = std::str::from_utf8(manifest).unwrap();
    assert!(text.contains("\"specification\""));
    assert!(text.contains("\"root_digest\""));
    unsafe { sf_buffer_free(buffer) };

    let mut error_buffer = [0 as c_char; 256];
    let mut failed_buffer = SfBuffer {
        data: ptr::null_mut(),
        len: 0,
    };
    let status = unsafe {
        sf_manifest_bytes(
            b"not json".as_ptr(),
            8,
            &raw const options,
            &raw mut failed_buffer,
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        )
    };
    assert_ne!(status, OK);
    assert!(failed_buffer.data.is_null());
    assert_eq!(failed_buffer.len, 0);
    assert_ne!(error_text(&error_buffer), "");
}

#[test]
fn manifest_path_matches_bytes_manifest() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("input.json");
    std::fs::write(&path, b"{\"a\":[1,2]}").unwrap();
    let path_text = CString::new(path.to_string_lossy().as_ref()).unwrap();
    let options = make_options(1, 0);
    let mut buffer = SfBuffer {
        data: ptr::null_mut(),
        len: 0,
    };
    let mut error = [0 as c_char; 256];
    let status = unsafe {
        sf_manifest_path(
            path_text.as_ptr(),
            &raw const options,
            &raw mut buffer,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(status, OK, "{}", error_text(&error));
    assert!(!buffer.data.is_null());
    unsafe { sf_buffer_free(buffer) };
}

#[test]
fn cancellation_token_handle_stops_work() {
    let token = sf_cancel_token_new();
    assert!(!token.is_null());
    let mut options = make_options(0, 0);
    options.cancel_token = token.cast_const();
    let (status, _, error) = call_bytes(b">a\nACGT\n", &options);
    assert_eq!(status, OK, "{error}");

    unsafe { sf_cancel_token_cancel(token.cast_const()) };
    assert_eq!(
        unsafe { sf_cancel_token_is_cancelled(token.cast_const()) },
        1
    );
    let (status, _, error) = call_bytes(b">a\nACGT\n", &options);
    assert_eq!(status, CANCELLED, "{error}");
    assert!(error.contains("cancelled"));
    unsafe { sf_cancel_token_free(token) };
}

#[test]
fn invalid_arguments_and_format_identifiers_return_errors() {
    let options = make_options(-1, 0);
    let (status, _, error) = call_bytes(b">a\nACGT\n", &options);
    assert_eq!(status, INVALID_ARGUMENT);
    assert_ne!(error, "");

    let mut digest = [0_u8; 32];
    let mut error = [0 as c_char; 256];
    let valid_options = make_options(0, 0);
    let status = unsafe {
        sf_fingerprint_bytes(
            ptr::null(),
            1,
            &raw const valid_options,
            digest.as_mut_ptr(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(status, INVALID_ARGUMENT);
    assert_ne!(error_text(&error), "");

    let status = unsafe {
        sf_fingerprint_bytes(
            b">a\nACGT\n".as_ptr(),
            8,
            ptr::null(),
            digest.as_mut_ptr(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(status, INVALID_ARGUMENT);

    let status = unsafe {
        sf_fingerprint_bytes(
            b">a\nACGT\n".as_ptr(),
            8,
            &raw const valid_options,
            ptr::null_mut(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(status, INVALID_ARGUMENT);

    let status = unsafe {
        sf_fingerprint_path(
            ptr::null(),
            &raw const valid_options,
            digest.as_mut_ptr(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(status, INVALID_ARGUMENT);

    let status = unsafe {
        sf_manifest_bytes(
            b"{}".as_ptr(),
            2,
            &raw const valid_options,
            ptr::null_mut(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(status, INVALID_ARGUMENT);
    let empty = SfBuffer {
        data: ptr::null_mut(),
        len: 0,
    };
    unsafe { sf_buffer_free(empty) };
}

#[test]
fn all_documented_format_identifiers_are_accepted() {
    for format in 0..=30 {
        let options = make_options(format, 0);
        let (status, _, error) = call_bytes(b"", &options);
        assert_ne!(status, INVALID_ARGUMENT, "format {format}: {error}");
    }
    let (status, _, _) = call_bytes(b"", &make_options(31, 0));
    assert_eq!(status, INVALID_ARGUMENT);
    let token = sf_cancel_token_new();
    assert_eq!(unsafe { sf_cancel_token_is_cancelled(ptr::null()) }, 0);
    unsafe { sf_cancel_token_free(token) };
}
