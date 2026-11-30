// Unit tests for Jenkins error classification, localized messages, and citation parsing.
import { describe, expect, it } from 'vitest';

import type { JenkinsFailure } from '../../../ui/types/jenkins.js';
import {
  isCertificateFailure,
  isServerGone,
  jenkinsFailureMessage,
  jenkinsOffQuestion,
  refusedField,
} from '../../../ui/utils/jenkins-messages.js';
import { parseCiteKey } from '../../../ui/utils/jenkins-places.js';

function pluginFailure(
  code:
    | 'certificate_expired'
    | 'certificate_mismatch'
    | 'certificate_untrusted'
    | 'name_taken'
    | 'server_not_found'
    | 'token_missing'
    | 'transport_not_allowed',
): JenkinsFailure {
  return {
    error: { code, description: 'test', origin: 'plugin' },
    kind: 'core',
  };
}

describe('jenkins message and place helpers', () => {
  it('classifies certificate failures and missing server failures accurately', () => {
    expect(isCertificateFailure(pluginFailure('certificate_untrusted'))).toBe(true);
    expect(isCertificateFailure(pluginFailure('certificate_mismatch'))).toBe(true);
    expect(isCertificateFailure(pluginFailure('certificate_expired'))).toBe(true);
    expect(isCertificateFailure(pluginFailure('token_missing'))).toBe(false);
    expect(isCertificateFailure({ kind: 'ipc' })).toBe(false);

    expect(isServerGone(pluginFailure('server_not_found'))).toBe(true);
    expect(isServerGone(pluginFailure('token_missing'))).toBe(false);
  });

  it('extracts refused validation fields including transport and duplicate name errors', () => {
    const invalidUrl: JenkinsFailure = {
      error: {
        code: 'invalid_input',
        description: 'invalid',
        field: 'baseUrl',
        origin: 'host',
      },
      kind: 'core',
    };

    expect(refusedField(invalidUrl)).toBe('baseUrl');
    expect(refusedField(pluginFailure('transport_not_allowed'))).toBe('baseUrl');
    expect(refusedField(pluginFailure('name_taken'))).toBe('name');
    expect(jenkinsFailureMessage(invalidUrl)).not.toBe('');
    expect(jenkinsFailureMessage(pluginFailure('transport_not_allowed'))).not.toBe('');
    expect(jenkinsFailureMessage({ kind: 'ipc' })).not.toBe('');
  });

  it('pluralizes the turn-off confirmation message for active console log streams', () => {
    expect(jenkinsOffQuestion([{ code: 'log_streams', count: 1 }])).toContain('1');
    expect(jenkinsOffQuestion([{ code: 'log_streams', count: 4 }])).toContain('4');
    expect(jenkinsOffQuestion([{ code: 'log_streams', count: 0 }])).toBeNull();
  });

  it('parses Jenkins citation keys with line ranges and rejects malformed keys', () => {
    expect(parseCiteKey('srv-1/12/team-a%2Fbackend%2Fdeploy#L41-L43')).toEqual({
      buildNumber: 12,
      endLine: 43,
      jobPath: 'team-a/backend/deploy',
      serverId: 'srv-1',
      startLine: 41,
    });
    expect(parseCiteKey('srv-1/5/simple-build')).toEqual({
      buildNumber: 5,
      endLine: null,
      jobPath: 'simple-build',
      serverId: 'srv-1',
      startLine: null,
    });
    expect(parseCiteKey('srv-1/0/simple-build')).toBeNull();
    expect(parseCiteKey('broken-key')).toBeNull();
  });
});
