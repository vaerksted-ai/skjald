#pragma once

// Plain-C declarations for the dictation FFI surface exported from
// frontend/src-tauri/src/dictation/ffi.rs. Deliberately NOT added to bindings.h: that header
// wraps its declarations in `namespace ffi { extern "C" { ... } }`, which is a C++-only
// construct - Swift's bridging-header importer compiles headers as plain C/Objective-C and
// cannot parse `namespace`. Included from skjald_iOS-Bridging-Header.h so
// QuickDictationIntent.swift can call these directly.

#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

bool skjald_quick_dictation_is_active(void);
// Returns NULL on success, or an owned error message on failure (pass to skjald_free_string).
char *skjald_quick_dictation_start(void);
// Always returns an owned string (pass to skjald_free_string): the transcript on success
// (*out_ok = true, possibly empty if no speech was detected) or an error message on failure
// (*out_ok = false). out_ok may be NULL if the caller doesn't need it.
char *skjald_quick_dictation_stop(bool *out_ok);
void skjald_free_string(char *ptr);

#ifdef __cplusplus
}
#endif
