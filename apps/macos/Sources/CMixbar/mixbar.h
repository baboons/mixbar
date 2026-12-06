// C interface of the Rust engine (crates/mixbar-ffi). Every request and response is a JSON
// document in the protocol defined in crates/mixbar-core/src/protocol.rs.
#ifndef MIXBAR_H
#define MIXBAR_H

#ifdef __cplusplus
extern "C" {
#endif

/// Starts the audio engine and the Unix socket server used by the CLI and Raycast.
/// Returns NULL on success, or an error message to release with mixbar_free_string.
char *mixbar_start(void);

/// Handles one JSON request and returns the JSON response. Release with mixbar_free_string.
char *mixbar_request(const char *json);

/// Releases a string returned by mixbar_start or mixbar_request.
void mixbar_free_string(char *string);

/// Stops the engine: removes all taps (restoring every app's own audio), finishes any
/// recording, saves settings and closes the socket.
void mixbar_stop(void);

/// Engine version, as a static string.
const char *mixbar_version(void);

#ifdef __cplusplus
}
#endif

#endif
