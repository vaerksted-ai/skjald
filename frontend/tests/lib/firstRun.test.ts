import { describe, expect, test } from 'bun:test';

import {
  EMPTY_HOME,
  callAudioAnswer,
  deniedCopy,
  downloadedMb,
  emptyHomeBody,
  engineOption,
  engineValue,
  firstRunDeviceName,
  firstRunStep,
  formatMb,
  installBody,
  installButton,
  installPhase,
  installSize,
  installStage,
  installTitle,
  microphoneAnswer,
  overallPercent,
  parseEngineValue,
  partLabel,
  permissionsToAsk,
  summaryOption,
  welcomeCopy,
  welcomeView,
  type InstallPart,
} from '../../src/lib/firstRun';

const part = (status: InstallPart['status'], percent: number, mb: number): InstallPart => ({ status, percent, mb });

describe('first run steps', () => {
  test('welcome first, then install', () => {
    expect(firstRunStep(1)).toBe('welcome');
    expect(firstRunStep(2)).toBe('install');
  });

  test('a step saved by the six-step flow lands on install', () => {
    for (const saved of [3, 4, 5, 6]) expect(firstRunStep(saved)).toBe('install');
  });

  test('only a Mac asks for a second permission, and it is call audio', () => {
    expect(permissionsToAsk('mac')).toEqual(['microphone', 'callAudio']);
    for (const device of ['iphone', 'ipad', 'other'] as const) {
      expect(permissionsToAsk(device)).toEqual(['microphone']);
    }
  });
});

describe('welcome copy', () => {
  test('says the device by name', () => {
    expect(welcomeCopy('ipad').title).toBe('Nothing leaves this iPad.');
    expect(welcomeCopy('iphone').title).toBe('Nothing leaves this iPhone.');
    expect(welcomeCopy('mac').title).toBe('Nothing leaves this Mac.');
    expect(firstRunDeviceName('other')).toBe('computer');
  });

  test('iPhone and iPad never mention the call or system audio', () => {
    for (const device of ['iphone', 'ipad'] as const) {
      const copy = welcomeCopy(device);
      expect(copy.body).not.toMatch(/call/i);
      expect(copy.allow).toBe('Allow microphone');
    }
  });

  test('the Mac records the call and asks for system audio, not Screen Recording', () => {
    const copy = welcomeCopy('mac');
    expect(copy.body).toBe(
      'Skjald records the room and the call, writes it down, and gives you the outcome. Transcription happens on this Mac.',
    );
    expect(copy.allow).toBe('Allow microphone and system audio');
    expect(JSON.stringify(copy)).not.toMatch(/screen recording/i);
  });

  test('other desktops hear the call but need no second permission', () => {
    expect(welcomeCopy('other').body).toContain('the room and the call');
    expect(welcomeCopy('other').allow).toBe('Allow microphone');
  });

  test('has the design\'s three points, numbered', () => {
    expect(welcomeCopy('ipad').points.map((p) => p.n)).toEqual(['01', '02', '03']);
  });
});

describe('permission state to screen', () => {
  test('a refusal or "Not now" shows the denied view; otherwise the ask', () => {
    expect(welcomeView('not_determined', false)).toBe('ask');
    expect(welcomeView('authorized', false)).toBe('ask');
    expect(welcomeView('denied', false)).toBe('denied');
    expect(welcomeView('not_determined', true)).toBe('denied');
  });

  test('the microphone answer is granted only for true', () => {
    expect(microphoneAnswer(true)).toBe('authorized');
    expect(microphoneAnswer(false)).toBe('denied');
    expect(microphoneAnswer(null)).toBe('denied');
  });

  test('call audio is authorized when granted or when the platform has none', () => {
    expect(callAudioAnswer({ supported: true, status: 'granted' })).toBe('authorized');
    expect(callAudioAnswer({ supported: true, status: 'denied' })).toBe('denied');
    expect(callAudioAnswer({ supported: true, status: 'notRequested' })).toBe('denied');
    expect(callAudioAnswer({ supported: false, status: 'unsupported' })).toBe('authorized');
    expect(callAudioAnswer(null)).toBe('denied');
  });
});

describe('denied microphone', () => {
  test('gives the exact path per device', () => {
    expect(deniedCopy('mac', true).path).toBe('System Settings → Privacy & Security → Microphone → Skjald');
    expect(deniedCopy('ipad', true).path).toBe('Settings → Skjald → Microphone');
    expect(deniedCopy('iphone', true).path).toBe('Settings → Skjald → Microphone');
  });

  test('the Mac opens System Settings after a refusal; iOS can only look again', () => {
    expect(deniedCopy('mac', true).action).toEqual({ kind: 'open-settings', label: 'Open System Settings' });
    expect(deniedCopy('iphone', true).action).toEqual({ kind: 'recheck', label: 'Check again' });
    expect(deniedCopy('other', true).action.kind).toBe('recheck');
  });

  test('before Skjald has asked, the button asks: the app is not in the system list yet', () => {
    for (const device of ['mac', 'iphone', 'ipad', 'other'] as const) {
      expect(deniedCopy(device, false).action).toEqual({ kind: 'ask', label: 'Allow microphone' });
    }
  });

  test('keeps the design words', () => {
    const copy = deniedCopy('ipad', true);
    expect(copy.title).toBe('Skjald cannot hear anything.');
    expect(copy.skip).toBe('Continue without recording');
    expect(copy.body).toContain('saved sessions, search, export');
  });
});

describe('model choices', () => {
  test('the picker value round-trips and refuses nonsense', () => {
    const option = engineOption('parakeet', 'parakeet-tdt-0.6b-v3-int8');
    expect(parseEngineValue(engineValue(option))).toEqual({ provider: 'parakeet', model: 'parakeet-tdt-0.6b-v3-int8' });
    expect(parseEngineValue('deepgram::nova')).toBeNull();
    expect(parseEngineValue('parakeet')).toBeNull();
  });

  test('a model the list does not know still gets a row, sized like its provider', () => {
    const option = engineOption('localWhisper', 'large-v9');
    expect(option.name).toBe('large-v9');
    expect(option.sizeMb).toBeGreaterThan(0);
    expect(summaryOption('mystery:1b').name).toBe('mystery:1b');
  });

  test('the size of the outcome model comes from the known list', () => {
    expect(summaryOption('gemma3:1b').sizeMb).toBe(1019);
  });

  test('sizes read in MB under a gigabyte and GB above', () => {
    expect(formatMb(0)).toBe('');
    expect(formatMb(670)).toBe('670 MB');
    expect(formatMb(2270)).toBe('2.3 GB');
  });
});

describe('install progress', () => {
  const speech = (status: InstallPart['status'], percent = 0) => part(status, percent, 600);
  const outcome = (status: InstallPart['status'], percent = 0) => part(status, percent, 400);

  test('overall progress weights each model by its size', () => {
    expect(overallPercent([speech('downloading', 100), outcome('downloading', 0)])).toBe(60);
    expect(overallPercent([speech('downloading', 50), outcome('downloading', 50)])).toBe(50);
  });

  test('a ready model counts in full; a skipped one not at all', () => {
    expect(overallPercent([speech('ready'), outcome('downloading', 0)])).toBe(60);
    expect(overallPercent([speech('downloading', 50), outcome('skipped')])).toBe(50);
    expect(downloadedMb([speech('ready'), outcome('skipped')])).toBe(600);
  });

  test('nothing to download reads 0, and wild reports stay within 0 to 100', () => {
    expect(overallPercent([])).toBe(0);
    expect(overallPercent([speech('downloading', 250)])).toBe(100);
    expect(overallPercent([speech('downloading', Number.NaN)])).toBe(0);
  });

  test('phase follows the speech model; the language model may still be arriving', () => {
    expect(installPhase({ started: false, speech: 'idle', outcome: 'idle' })).toBe('idle');
    expect(installPhase({ started: true, speech: 'downloading', outcome: 'downloading' })).toBe('downloading');
    expect(installPhase({ started: true, speech: 'ready', outcome: 'downloading' })).toBe('speech-ready');
    expect(installPhase({ started: true, speech: 'ready', outcome: 'failed' })).toBe('speech-ready');
    expect(installPhase({ started: true, speech: 'ready', outcome: 'ready' })).toBe('ready');
    expect(installPhase({ started: true, speech: 'ready', outcome: 'skipped' })).toBe('ready');
    expect(installPhase({ started: true, speech: 'failed', outcome: 'downloading' })).toBe('failed');
  });

  test('titles are the design\'s three, plus one for a stopped download', () => {
    expect(installTitle('idle')).toBe('One download, then never again.');
    expect(installTitle('downloading')).toBe('Fetching the models.');
    expect(installTitle('ready')).toBe('Ready, and offline from here.');
    expect(installTitle('failed')).toBe('The download stopped.');
  });

  test('the idle body names the device and the size', () => {
    expect(installBody('idle', 'ipad', 2270, 'idle')).toBe(
      'Skjald needs a speech model and a small language model on this iPad. About 2.3 GB once, and no network after that.',
    );
    expect(installBody('idle', 'mac', 670, 'skipped')).toBe(
      'Skjald needs a speech model on this Mac. About 670 MB once, and no network after that.',
    );
  });

  test('never promises recording before the speech model is in place', () => {
    for (const phase of ['downloading', 'speech-ready'] as const) {
      expect(installBody(phase, 'ipad', 1000, 'downloading')).not.toMatch(/already record/i);
    }
    expect(installBody('downloading', 'ipad', 1000, 'downloading')).toContain('the moment the speech model is in place');
  });

  test('the done body says what lives on the device', () => {
    expect(installBody('ready', 'iphone', 1000, 'ready')).toContain('Both models live on this iPhone now.');
    expect(installBody('ready', 'iphone', 1000, 'skipped')).toContain('The speech model lives on this iPhone now.');
  });

  test('stage and size lines', () => {
    const parts = [speech('downloading', 50), outcome('downloading', 50)];
    expect(installStage('idle')).toBe('Not started');
    expect(installSize('idle', parts)).toBe('1.0 GB');
    expect(installSize('downloading', parts)).toBe('500 MB of 1.0 GB');
    expect(installSize('ready', [speech('ready'), outcome('ready')])).toBe('1.0 GB on disk');
  });

  test('the button starts, waits, opens or retries', () => {
    expect(installButton('idle', 0)).toEqual({ label: 'Download and continue', action: 'start' });
    expect(installButton('downloading', 34)).toEqual({ label: 'Downloading · 34%', action: 'wait' });
    expect(installButton('speech-ready', 60)).toEqual({ label: 'Open Skjald', action: 'open' });
    expect(installButton('ready', 100)).toEqual({ label: 'Open Skjald', action: 'open' });
    expect(installButton('failed', 12)).toEqual({ label: 'Try again', action: 'retry' });
  });

  test('a row says what is required, what has arrived, or that it is done', () => {
    expect(partLabel('speech', speech('idle'))).toBe('Required to record');
    expect(partLabel('outcome', outcome('idle'))).toBe('Required for summaries');
    expect(partLabel('speech', speech('downloading', 50))).toBe('300 MB / 600 MB');
    expect(partLabel('speech', part('downloading', 42.4, 0))).toBe('42%');
    expect(partLabel('speech', speech('ready'))).toBe('Ready');
    expect(partLabel('outcome', outcome('skipped'))).toBe('Set up later');
    expect(partLabel('outcome', outcome('failed'))).toBe('Failed');
  });
});

describe('empty Home', () => {
  test('has the design\'s eyebrow and headline', () => {
    expect(EMPTY_HOME.eyebrow).toBe('No sessions yet');
    expect(EMPTY_HOME.title).toBe('Your first meeting starts here.');
    expect(EMPTY_HOME.importLabel).toBe('Import an audio file');
  });

  test('the Mac drops a file on the window; iPhone and iPad pick one from Files', () => {
    expect(emptyHomeBody('mac')).toBe(
      'Press Record when a meeting starts, or drop an audio file on this window. Sessions appear in the timeline on the left, newest first.',
    );
    expect(emptyHomeBody('ipad')).toBe(
      'Press Record when a meeting starts, or import an audio file from Files. Sessions appear in the timeline on the left, newest first.',
    );
  });

  test('the iPhone has one column, so nothing is "on the left"', () => {
    expect(emptyHomeBody('iphone')).toBe(
      'Press Record when a meeting starts, or import an audio file from Files. Sessions appear here, newest first.',
    );
  });
});
