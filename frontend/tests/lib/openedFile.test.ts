import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  isOpenablePath,
  nextOpenedAction,
  openedWaitNotice,
  shareFooterVisible,
} from '../../src/lib/openedFile';

describe('isOpenablePath', () => {
  test('accepts audio, video and transcripts, any case', () => {
    for (const p of [
      '/c/import-inbox/1/Voice Memo.m4a',
      '/x/a.CAF',
      'C:\\Users\\me\\call.mp3',
      '/x/zoom.mp4',
      '/x/clip.mov',
      '/x/notes.txt',
      '/x/subs.vtt',
    ]) {
      expect(isOpenablePath(p)).toBe(true);
    }
  });

  test('rejects other files, empty values and bare extensions', () => {
    for (const p of ['/x/a.pdf', '/x/a', '/x/.m4a', '/x/a.', '', null, undefined, '/x.m4a/readme']) {
      expect(isOpenablePath(p)).toBe(false);
    }
  });
});

describe('nextOpenedAction', () => {
  const path = '/c/a.m4a';
  test('opens at once when idle', () => {
    expect(nextOpenedAction({ path, recording: false, importing: false })).toBe('open');
  });
  test('waits during a recording and during an import', () => {
    expect(nextOpenedAction({ path, recording: true, importing: false })).toBe('wait');
    expect(nextOpenedAction({ path, recording: false, importing: true })).toBe('wait');
  });
  test('opens after Stop: the same file, recording now false', () => {
    expect(nextOpenedAction({ path, recording: true, importing: false })).toBe('wait');
    expect(nextOpenedAction({ path, recording: false, importing: false })).toBe('open');
  });
  test('ignores an unusable path', () => {
    expect(nextOpenedAction({ path: '/c/a.pdf', recording: false, importing: false })).toBe('ignore');
    expect(nextOpenedAction({ path: null, recording: false, importing: false })).toBe('ignore');
  });
});

describe('copy', () => {
  test('wait notice names what it waits for', () => {
    expect(openedWaitNotice({ recording: true, importing: false })).toContain('recording');
    expect(openedWaitNotice({ recording: false, importing: true })).toContain('import');
    expect(openedWaitNotice({ recording: false, importing: false })).toBeNull();
  });
  test('share footer only where the OS can send files', () => {
    expect(shareFooterVisible('iphone')).toBe(true);
    expect(shareFooterVisible('ipad')).toBe(true);
    expect(shareFooterVisible('mac')).toBe(true);
    expect(shareFooterVisible('other')).toBe(false);
  });
});

describe('Info.plist document types', () => {
  const plist = readFileSync(join(__dirname, '../../src-tauri/Info.plist'), 'utf8');
  test('declares the audio, video and text types, not in place, as Alternate', () => {
    expect(plist).toContain('CFBundleDocumentTypes');
    for (const uti of ['public.audio', 'com.apple.m4a-audio', 'public.mp3', 'com.microsoft.waveform-audio', 'com.apple.coreaudio-format', 'public.movie', 'public.plain-text']) {
      expect(plist).toContain(`<string>${uti}</string>`);
    }
    expect(plist).toMatch(/<key>LSSupportsOpeningDocumentsInPlace<\/key>\s*<false\/>/);
    expect(plist).not.toContain('<string>Owner</string>');
    expect(plist).not.toContain('<string>Default</string>');
  });
});
