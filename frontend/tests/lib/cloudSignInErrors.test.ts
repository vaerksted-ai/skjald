import { describe, expect, test } from 'bun:test';

import { AUTH_ERROR_COPY, type AuthErrorKind, classifyAuthError } from '../../src/lib/cloudState';

// "Email me a code" used to say "Could not sign in. Try again." for everything it did not recognise,
// including a build with no service address, where no request is made at all. The sentences below are
// what the Rust core really produces (CloudError's Display, skjald-core/src/cloud/processing.rs, behind the
// "The cloud service answered with an error: " prefix for a Service error). If one changes there, change it here.
describe('sign-in errors say what failed', () => {
  test.each<[string, AuthErrorKind]>([
    // No service address: the build was made without SKJALD_CLOUD_URL and nothing was sent.
    ['Cloud processing is not available yet.', 'no_address'],
    // The service wants a newer app (426 upgrade_required).
    ['Update Skjald to keep using Cloud', 'update_needed'],
    // The service answered, and it was not a wrong code or a rate limit.
    ['The cloud service answered with an error: HTTP 500', 'service_error'],
    ['The cloud service answered with an error: Send {email}', 'service_error'],
    // No network stays "no connection", although the core wraps it in the same Service error.
    ['The cloud service answered with an error: Could not reach Skjald Cloud: error sending request', 'offline'],
    // A refused code stays a wrong code.
    ['The cloud service answered with an error: That code is not right, or it has expired.', 'wrong_code'],
    ['Skjald Cloud asked us to wait. Try again in 30 seconds.', 'rate_limited'],
    ['something nobody planned for', 'other'],
  ])('%s -> %s', (message, kind) => expect(classifyAuthError(message)).toBe(kind));

  test('each new kind has its own sentence, none of them the generic one', () => {
    for (const kind of ['no_address', 'update_needed', 'service_error'] as const) {
      expect(AUTH_ERROR_COPY[kind]).not.toBe(AUTH_ERROR_COPY.other);
      expect(AUTH_ERROR_COPY[kind].length).toBeGreaterThan(10);
    }
    expect(AUTH_ERROR_COPY.no_address).toMatch(/Skjald Cloud address/);
  });
});
