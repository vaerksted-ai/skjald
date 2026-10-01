'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';

export interface SessionAudio {
  available: boolean;
  playing: boolean;
  /** Seconds. */
  current: number;
  duration: number;
  toggle: () => void;
  /** Seek to `t` seconds and play (tap a line). */
  playFrom: (t: number) => void;
  pause: () => void;
}

/**
 * Plays the session's recording through the asset protocol (`api_get_session`
 * allows exactly that file). Streams from disk - nothing is read into memory.
 */
export function useSessionAudio(path: string | null, fallbackDuration: number): SessionAudio {
  const audio = useRef<HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [current, setCurrent] = useState(0);
  const [duration, setDuration] = useState(fallbackDuration);

  useEffect(() => {
    if (!path) return;
    const el = new Audio(convertFileSrc(path));
    el.preload = 'metadata';
    audio.current = el;
    const onTime = () => setCurrent(el.currentTime);
    const onMeta = () => {
      if (Number.isFinite(el.duration) && el.duration > 0) setDuration(el.duration);
    };
    const onPlay = () => setPlaying(true);
    const onPause = () => setPlaying(false);
    el.addEventListener('timeupdate', onTime);
    el.addEventListener('loadedmetadata', onMeta);
    el.addEventListener('play', onPlay);
    el.addEventListener('pause', onPause);
    el.addEventListener('ended', onPause);
    return () => {
      el.pause();
      el.removeEventListener('timeupdate', onTime);
      el.removeEventListener('loadedmetadata', onMeta);
      el.removeEventListener('play', onPlay);
      el.removeEventListener('pause', onPause);
      el.removeEventListener('ended', onPause);
      el.src = '';
      audio.current = null;
    };
  }, [path]);

  useEffect(() => {
    if (!path) setDuration(fallbackDuration);
  }, [path, fallbackDuration]);

  const play = useCallback(() => {
    audio.current?.play().catch((e) => console.warn('[SessionAudio] play failed:', e));
  }, []);

  return {
    available: !!path,
    playing,
    current,
    duration,
    toggle: () => (playing ? audio.current?.pause() : play()),
    playFrom: (t: number) => {
      if (!audio.current) return;
      audio.current.currentTime = Math.max(0, t);
      setCurrent(Math.max(0, t));
      play();
    },
    pause: () => audio.current?.pause(),
  };
}
