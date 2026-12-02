/*
 * Kurt's engine, for the macOS application.
 *
 * An engine is one workspace folder. Requests go to the same API the
 * engine's handlers answer (`GET /api/status`, `POST /api/ask`, ...) and
 * come back as a status, headers and a body, without any socket.
 *
 * Every function may be called from any thread; `kurt_engine_request`
 * blocks until the answer is ready, so call it off the main thread.
 */

#ifndef KURT_H
#define KURT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct KurtEngine KurtEngine;

typedef struct KurtResponse {
    uint16_t status;
    /* A JSON object of the response headers, names in lower case. */
    char *headers;
    uint8_t *body;
    size_t body_len;
} KurtResponse;

/*
 * Opens an engine. `config_json` is an object with `data_dir` and
 * `workspace` (absolute paths) and optionally `kb_extra`, `corpus_url`,
 * `snark_express_api` and `fetch_timeout_secs`. On failure returns NULL and,
 * when `error` is not NULL, stores a message there (free it with
 * `kurt_string_free`).
 */
KurtEngine *kurt_engine_open(const char *config_json, char **error);

/*
 * Answers one request. `uri` is a path with its query; `headers_json` is
 * NULL or a JSON object of header names and values; `body` may be NULL
 * when `body_len` is 0. Free the response with `kurt_response_free`.
 */
KurtResponse kurt_engine_request(const KurtEngine *engine,
                                 const char *method,
                                 const char *uri,
                                 const char *headers_json,
                                 const uint8_t *body,
                                 size_t body_len);

void kurt_response_free(KurtResponse response);

void kurt_engine_close(KurtEngine *engine);

void kurt_string_free(char *s);

/* The engine's version, such as "0.2.0". Static: do not free. */
const char *kurt_version(void);

#ifdef __cplusplus
}
#endif

#endif /* KURT_H */
