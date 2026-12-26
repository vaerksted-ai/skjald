import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

import {
  EMPTY_HOME,
  deniedCopy,
  downloadedMb,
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
  PART_NAMES,
  partLabel,
  summaryOption,
  welcomeCopy,
  welcomeProgress,
  EMPTY_STATES,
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
});

describe('welcome copy', () => {
  test('the title says the device in the prototype words', () => {
    expect(welcomeCopy('iphone').title).toBe('Meetings, remembered. On your phone only.');
    expect(welcomeCopy('ipad').title).toBe('Meetings, remembered. On your iPad only.');
    expect(welcomeCopy('mac').title).toBe('Meetings, remembered. On your Mac only.');
    expect(firstRunDeviceName('other')).toBe('computer');
  });

  test("the three numbered points and the button are the prototype's", () => {
    const copy = welcomeCopy('iphone');
    expect(copy.points).toEqual([
      { n: '01', text: 'Record the room' },
      { n: '02', text: 'Read the outcome, ask it anything' },
      { n: '03', text: 'Send it where your work lives' },
    ]);
    expect(copy.next).toBe('Continue');
    expect(copy.notNow).toBe('Not now');
  });

  test('iPhone and iPad never promise a call', () => {
    for (const device of ['iphone', 'ipad'] as const) {
      expect(JSON.stringify(welcomeCopy(device))).not.toMatch(/call/i);
    }
  });

  test('iPhone and iPad in a build with call audio may say the call, desktops unchanged', () => {
    for (const device of ['iphone', 'ipad'] as const) {
      const copy = welcomeCopy(device, true);
      expect(copy.points[0].text).toBe('Record the room or a call');
      expect(copy.body).toContain('in the room or on a call');
      expect(JSON.stringify(welcomeCopy(device, false))).not.toMatch(/call/i);
    }
    // Only the Mac asks for the system audio permission, whatever the phone build carries.
    expect(welcomeCopy('iphone', true).permissions.others).toBeNull();
  });

  test('desktops may record a call, and say so', () => {
    for (const device of ['mac', 'other'] as const) {
      const copy = welcomeCopy(device);
      expect(copy.points[0].text).toBe('Record the room or a call');
      expect(copy.body).toContain('in the room or on a call');
    }
  });

  test('the permissions checklist always has the microphone row, and only the Mac a system audio row', () => {
    const { permissions } = welcomeCopy('iphone');
    expect(permissions.mine).toBe('Transcribe my voice');
    // App Review 5.1.1(iv): no custom "Allow microphone" button; the screen's one button is Continue.
    expect(JSON.stringify(permissions)).not.toMatch(/allow microphone/i);
    // Not screen recording: the permission is System Audio Recording, and only the Mac asks for it.
    expect(JSON.stringify(welcomeCopy('mac'))).not.toMatch(/screen recording/i);
    expect(welcomeCopy('mac').permissions.others).toBe('Transcribe other people\u2019s voices');
    expect(welcomeCopy('mac').permissions.allowSystemAudio).toBe('Allow system audio');
    expect(JSON.stringify(welcomeCopy('iphone').notifications)).not.toMatch(/turn on/i);
    expect(welcomeCopy('iphone').permissions.others).toBeNull();
    expect(welcomeCopy('other').permissions.others).toBeNull();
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
      expect(deniedCopy(device, false).action).toEqual({ kind: 'ask', label: 'Continue' });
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

  test("titles are the prototype's, plus one for a stopped download", () => {
    expect(installTitle('idle', 'iphone')).toBe('Getting the model onto your phone.');
    expect(installTitle('downloading', 'ipad')).toBe('Getting the model onto your iPad.');
    expect(installTitle('speech-ready', 'mac')).toBe('Getting the model onto your Mac.');
    expect(installTitle('ready', 'iphone')).toBe('Ready. Everything runs here.');
    expect(installTitle('failed', 'iphone')).toBe('The download stopped.');
  });

  test('the idle body is the prototype line and names the device', () => {
    expect(installBody('idle', 'iphone', 'idle')).toBe(
      'One download. After this, every meeting is transcribed on this phone, offline, for free.',
    );
    expect(installBody('idle', 'mac', 'skipped')).toContain('on this Mac, offline');
  });

  test('never promises recording before the speech model is in place', () => {
    for (const phase of ['downloading', 'speech-ready'] as const) {
      expect(installBody(phase, 'ipad', 'downloading')).not.toMatch(/already record/i);
    }
    expect(installBody('downloading', 'ipad', 'downloading')).toContain('the moment the speech model is in place');
  });

  test('the done body says what lives on the device', () => {
    expect(installBody('ready', 'iphone', 'ready')).toContain('Both models live on this iPhone now.');
    expect(installBody('ready', 'iphone', 'skipped')).toContain('The speech model lives on this iPhone now.');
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

  test('a row says Installed, its percent, or that it is waiting', () => {
    expect(partLabel('speech', speech('idle'))).toBe('Waiting');
    expect(partLabel('speech', speech('downloading', 50))).toBe('50%');
    expect(partLabel('speech', part('downloading', 42.4, 0))).toBe('42%');
    expect(partLabel('speech', speech('ready'))).toBe('Installed');
    expect(partLabel('outcome', outcome('skipped'))).toBe('Set up later');
    expect(partLabel('outcome', outcome('failed'))).toBe('Failed');
    expect(PART_NAMES).toEqual({ speech: 'Transcriber', outcome: 'Writer' });
  });
});

describe('empty Home', () => {
  test('is the one line the design draws', () => {
    expect(EMPTY_HOME.line).toBe('Nothing yet. Press Record when you are ready.');
  });
});

describe('first run progress and copy fixes', () => {
  test('the bar counts four steps without a paired watch and five with one', () => {
    expect(welcomeProgress('intro')).toEqual({ step: 1, of: 4, label: 'Step 1 of 4' });
    expect(welcomeProgress('calendar').step).toBe(3);
    expect(welcomeProgress('notifications').step).toBe(4);
    expect(welcomeProgress('intro', true)).toEqual({ step: 1, of: 5, label: 'Step 1 of 5' });
    expect(welcomeProgress('watch', true)).toEqual({ step: 5, of: 5, label: 'Step 5 of 5' });
  });

  test('the upload promise names the outside model on a desktop, where Settings offers one', () => {
    for (const device of ['mac', 'other'] as const) {
      const copy = welcomeCopy(device);
      expect(copy.body).toEndWith(
        'Nothing is uploaded unless you turn on Skjald Cloud or choose an outside model for the write-up.',
      );
      expect(copy.permissions.body).toEndWith(
        'Audio never leaves it unless you turn on Skjald Cloud. An outside model for the write-up only receives the transcript text.',
      );
    }
    // The phones have no model picker, so the promise there stays unconditional.
    expect(welcomeCopy('iphone').body).toEndWith('Nothing is uploaded unless you turn on Skjald Cloud.');
    expect(welcomeCopy('ipad').permissions.body).toEndWith('Audio never leaves it unless you turn on Skjald Cloud.');
  });

  test('the microphone purpose string names the outside model too', () => {
    const plist = readFileSync(join(__dirname, '../../src-tauri/Info.plist'), 'utf8');
    const mic = /<key>NSMicrophoneUsageDescription<\/key>\s*<string>([^<]*)<\/string>/.exec(plist)?.[1];
    expect(mic).toContain('outside model');
  });

  test('iPhone and iPad calendar screen has no Google/Outlook button text and no Not now (it is one Continue)', () => {
    const { devicePoints } = welcomeCopy('ipad').calendar;
    expect(devicePoints[0]!.text).toBe('Uses the calendars on this iPad');
    expect(JSON.stringify(devicePoints)).not.toMatch(/not now/i);
  });

  test('the calendar step offers only Google and Outlook', () => {
    const calendar = welcomeCopy('iphone').calendar;
    expect(calendar.google).toBe('Connect Google Calendar');
    expect(calendar.outlook).toBe('Connect Outlook Calendar');
  });

  test('empty states carry the prototype copy', () => {
    expect(EMPTY_STATES.calendar.title).toBe('Your calendar is off.');
    expect(EMPTY_STATES.calendar.body('phone')).toBe(
      'Turn it on to see today\u2019s meetings and get a reminder before they start. Events stay on the phone.',
    );
    expect(EMPTY_STATES.microphone.alternative).toBe('Import a recording instead');
  });
});
