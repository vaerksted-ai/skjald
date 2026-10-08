/**
 * Supported audio file extensions for import and retranscription.
 * IMPORTANT: Keep in sync with AUDIO_EXTENSIONS in skjald-core/src/audio_files.rs
 *
 * Includes:
 * - Native formats: MP4, M4A, WAV, MP3, FLAC, OGG, AAC
 * - FFmpeg-backed: MKV, WebM, WMA, CAF, AIFF, Opus, AMR (and anything Symphonia cannot decode)
 */
export const AUDIO_EXTENSIONS = [
  'mp4', 'm4a', 'm4b', 'mov', '3gp', 'wav', 'mp3', 'flac', 'ogg', 'oga', 'opus', 'aac',
  'aiff', 'aif', 'caf', 'amr', '3ga', 'mkv', 'webm', 'wma',
] as const;

/**
 * Text transcripts can be imported too (no audio, nothing is transcribed).
 * IMPORTANT: Keep in sync with TRANSCRIPT_EXTENSIONS in skjald-core/src/importing/transcript.rs
 */
export const TRANSCRIPT_EXTENSIONS = ['srt', 'vtt', 'txt'] as const;

export type AudioExtension = typeof AUDIO_EXTENSIONS[number];
export type TranscriptExtension = typeof TRANSCRIPT_EXTENSIONS[number];

export const isTranscriptExtension = (ext: string): ext is TranscriptExtension =>
  (TRANSCRIPT_EXTENSIONS as readonly string[]).includes(ext.toLowerCase());

/** Anything the import page accepts: audio, video or a text transcript. */
export const isImportableExtension = (ext: string): boolean =>
  isAudioExtension(ext.toLowerCase()) || isTranscriptExtension(ext);

/** `format` as reported by the core (upper case, e.g. "VTT"). */
export const isTranscriptFormat = (format: string | null | undefined): boolean =>
  !!format && isTranscriptExtension(format);

export const isAudioExtension = (ext: string): ext is AudioExtension =>{
  return (AUDIO_EXTENSIONS as readonly string[]).includes(ext);
}

/**
 * Human-readable format names for display
 */
export const AUDIO_FORMAT_DISPLAY_NAMES: Record<AudioExtension, string> = {
  mp4: 'MP4',
  m4a: 'M4A',
  wav: 'WAV',
  mp3: 'MP3',
  flac: 'FLAC',
  ogg: 'OGG',
  aac: 'AAC',
  mkv: 'MKV',
  webm: 'WebM',
  wma: 'WMA',
  m4b: 'M4B',
  mov: 'MOV',
  '3gp': '3GP',
  oga: 'OGA',
  opus: 'Opus',
  aiff: 'AIFF',
  aif: 'AIF',
  caf: 'CAF',
  amr: 'AMR',
  '3ga': '3GA',
};

/**
 * Get comma-separated list for UI display
 * Example: "MP4, M4A, WAV, MP3, FLAC, OGG, AAC, MKV, WebM, WMA"
 */
export function getAudioFormatsDisplayList(): string {
  return [
    ...AUDIO_EXTENSIONS.map(ext => AUDIO_FORMAT_DISPLAY_NAMES[ext]),
    ...TRANSCRIPT_EXTENSIONS.map(ext => ext.toUpperCase()),
  ].join(', ');
}

/**
 * The same list as a design-handoff format line ("MP4 · M4A · WAV · ..."), for the import
 * dialog and the drop overlay.
 */
export function getAudioFormatsDotList(): string {
  return [
    ...AUDIO_EXTENSIONS.map(ext => AUDIO_FORMAT_DISPLAY_NAMES[ext]),
    ...TRANSCRIPT_EXTENSIONS.map(ext => ext.toUpperCase()),
  ].join(' · ');
}
