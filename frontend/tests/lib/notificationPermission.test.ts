import { describe, expect, test } from 'bun:test';
import { remindersOffCopy } from '../../src/lib/notificationPermission';

describe('remindersOffCopy', () => {
  test('says nothing unless the permission was refused', () => {
    expect(remindersOffCopy(null, 'iPhone')).toBeNull();
    expect(remindersOffCopy('granted', 'iPhone')).toBeNull();
    expect(remindersOffCopy('prompt', 'iPhone')).toBeNull();
  });

  test('names the device-specific place to turn notifications back on', () => {
    expect(remindersOffCopy('denied', 'iPhone')?.body).toContain('Settings › Notifications › Skjald');
    expect(remindersOffCopy('denied', 'Mac')?.body).toContain('System Settings › Notifications › Skjald');
  });

  test('says recording still works', () => {
    const copy = remindersOffCopy('denied', 'iPad');
    expect(copy?.title).toBe('Reminders are off');
    expect(copy?.body).toContain('Recording still works');
  });
});
