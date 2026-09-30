import { describe, expect, test } from 'bun:test';

import {
  TYPE_CHARS,
  TYPE_MS,
  askDisclosure,
  askPlaceholder,
  typewriterSlice,
  typewriterSteps,
} from '../../src/components/session/askState';

describe('typewriter', () => {
  test('types two characters every 18 ms', () => {
    expect(TYPE_CHARS).toBe(2);
    expect(TYPE_MS).toBe(18);
    expect(typewriterSlice('Price holds.', 0)).toBe('');
    expect(typewriterSlice('Price holds.', 1)).toBe('Pr');
    expect(typewriterSlice('Price holds.', 3)).toBe('Price ');
  });

  test('ends on the whole text, and never past it', () => {
    const text = 'Week 41.';
    expect(typewriterSteps(text)).toBe(4);
    expect(typewriterSlice(text, 4)).toBe(text);
    expect(typewriterSlice(text, 99)).toBe(text);
    expect(typewriterSteps('')).toBe(0);
    expect(typewriterSlice('', 3)).toBe('');
  });

  test('does not cut an emoji in half', () => {
    // 'a' + a surrogate pair: the second step would end between its halves.
    expect(typewriterSlice('a😀b', 1)).toBe('a😀');
  });
});

describe('placeholder', () => {
  test('changes once there is an answer', () => {
    expect(askPlaceholder(false)).toBe('Ask this meeting anything');
    expect(askPlaceholder(true)).toBe('Ask something else');
  });
});

describe('askDisclosure', () => {
  test('says nothing for the models on this device', () => {
    expect(askDisclosure('builtin-ai', 'Mac')).toBeNull();
    expect(askDisclosure('ollama', 'Mac')).toBeNull();
  });

  test('names a cloud provider and says the question leaves the device', () => {
    expect(askDisclosure('claude', 'Mac')).toBe(
      'Claude answers this. Your question and the lines it reads leave this Mac.',
    );
    expect(askDisclosure('groq', 'phone')).toContain('leave this phone');
    expect(askDisclosure('custom-openai', 'iPad')).toContain('your OpenAI-compatible server');
  });

  test('says nothing when the configuration is not known', () => {
    expect(askDisclosure(null, 'Mac')).toBeNull();
    expect(askDisclosure(undefined, 'Mac')).toBeNull();
  });
});
