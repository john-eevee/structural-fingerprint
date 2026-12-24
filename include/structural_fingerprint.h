#ifndef STRUCTURAL_FINGERPRINT_H
#define STRUCTURAL_FINGERPRINT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * C ABI for libstructural_fingerprint.a (or a future cdylib).
 *
 * Link the Rust static library and import this header from Swift via a
 * bridging header or C module map. All functions return SF_STATUS_OK on
 * success. Error outputs are written to the optional caller-provided
 * error_buf as NUL-terminated UTF-8 strings.
 */

typedef struct SfCancellationToken SfCancellationToken;

/* Status values returned by FFI functions. */
enum {
    SF_STATUS_OK = 0,
    SF_STATUS_CANCELLED = 1,
    SF_STATUS_INVALID_ARGUMENT = 2,
    SF_STATUS_INVALID_INPUT = 3,
    SF_STATUS_IO_ERROR = 4,
    SF_STATUS_INTERNAL = 5
};

/* Format identifiers accepted in SfOptions.format. */
enum {
    SF_FORMAT_FASTA = 0,
    SF_FORMAT_JSON = 1,
    SF_FORMAT_FASTQ = 2,
    SF_FORMAT_CSV = 3,
    SF_FORMAT_TSV = 4,
    SF_FORMAT_JSON_LINES = 5,
    SF_FORMAT_TOML = 6,
    SF_FORMAT_BED = 7,
    SF_FORMAT_GFF3 = 8,
    SF_FORMAT_GTF = 9,
    SF_FORMAT_VCF = 10,
    SF_FORMAT_BCF = 11,
    SF_FORMAT_NPY = 12,
    SF_FORMAT_NPZ = 13,
    SF_FORMAT_YAML = 14,
    SF_FORMAT_XML = 15,
    SF_FORMAT_GRAPHML = 16,
    SF_FORMAT_NEWICK = 17,
    SF_FORMAT_MATRIX_MARKET = 18,
    SF_FORMAT_SQLITE = 19,
    SF_FORMAT_TAR = 20,
    SF_FORMAT_ZIP = 21,
    SF_FORMAT_ARROW = 22,
    SF_FORMAT_PARQUET = 23,
    SF_FORMAT_HDF5 = 24,
    SF_FORMAT_NETCDF = 25,
    SF_FORMAT_SAM = 26,
    SF_FORMAT_BAM = 27,
    SF_FORMAT_CRAM = 28,
    SF_FORMAT_GENBANK = 29,
    SF_FORMAT_EMBL = 30
};

/* Mode identifiers accepted in SfOptions.mode. */
enum {
    SF_MODE_STRUCTURAL = 0,
    SF_MODE_ORDER_INDEPENDENT = 1,
    SF_MODE_SEQUENCE_MULTISET = 2,
    SF_MODE_READ_MULTISET = 3
};

typedef struct {
    /* Artifact format identifier. */
    int32_t format;
    /* Structural equivalence mode identifier. */
    int32_t mode;
    /* Optional cancellation token handle; may be NULL. */
    const SfCancellationToken *cancel_token;
    /* Optional FASTA reference bytes for CRAM files; may be NULL when length is 0. */
    const uint8_t *reference_fasta;
    /* Byte length of reference_fasta. */
    size_t reference_fasta_len;
} SfOptions;

typedef struct {
    /* Owned bytes; NULL on error or empty output. */
    uint8_t *data;
    /* Byte length of data. */
    size_t len;
} SfBuffer;

SfCancellationToken *sf_cancel_token_new(void);
void sf_cancel_token_cancel(const SfCancellationToken *token);
int32_t sf_cancel_token_is_cancelled(const SfCancellationToken *token);
void sf_cancel_token_free(SfCancellationToken *token);

/* Write a 32-byte structural digest to out_digest. */
int32_t sf_fingerprint_bytes(
    const uint8_t *data,
    size_t data_len,
    const SfOptions *options,
    uint8_t *out_digest,
    char *error_buf,
    size_t error_buf_len
);

int32_t sf_fingerprint_path(
    const char *path,
    const SfOptions *options,
    uint8_t *out_digest,
    char *error_buf,
    size_t error_buf_len
);

/* Return an owned JSON manifest buffer; free it with sf_buffer_free. */
int32_t sf_manifest_bytes(
    const uint8_t *data,
    size_t data_len,
    const SfOptions *options,
    SfBuffer *out_manifest,
    char *error_buf,
    size_t error_buf_len
);

int32_t sf_manifest_path(
    const char *path,
    const SfOptions *options,
    SfBuffer *out_manifest,
    char *error_buf,
    size_t error_buf_len
);

void sf_buffer_free(SfBuffer buffer);

#ifdef __cplusplus
}
#endif

#endif /* STRUCTURAL_FINGERPRINT_H */
