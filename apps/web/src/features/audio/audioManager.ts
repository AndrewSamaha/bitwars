"use client";

import { Howl, Howler } from "howler";
import { audioUrl, type SfxDefinition } from "@/features/audio/sfxCatalog";

export { SoundEffect } from "@/features/audio/sfxCatalog";

export type AudioSource = string | string[];

export enum BackgroundMusicState {
  Exploration = "exploration",
}

const backgroundMusicSources: Record<BackgroundMusicState, AudioSource> = {
  [BackgroundMusicState.Exploration]: "/audio/music/exploration_theme.ogg",
};

type MusicOptions = {
  volume?: number;
  fadeInMs?: number;
};

type SfxOptions = {
  volume?: number;
  pool?: number;
};

type RegisteredSfx = {
  sounds: Howl[];
  sourceVolume: number;
};

export type AudioStatus = {
  muted: boolean;
  musicPlaying: boolean;
};

const clampVolume = (volume: number) => Math.min(1, Math.max(0, volume));

class AudioManager {
  private masterVolume = 1;
  private musicVolume = 0.35;
  private sfxVolume = 0.8;
  private music: Howl | null = null;
  private musicState: BackgroundMusicState | null = null;
  private musicSourceVolume = 1;
  private readonly effects = new Map<string, RegisteredSfx>();
  private muted = false;
  private readonly listeners = new Set<() => void>();
  private status: AudioStatus = { muted: false, musicPlaying: false };

  private emitChange(): void {
    this.status = {
      muted: this.muted,
      musicPlaying: this.music?.playing() === true,
    };
    for (const listener of this.listeners) listener();
  }

  getStatus(): AudioStatus {
    return this.status;
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  async unlock(): Promise<void> {
    Howler.volume(this.masterVolume);
    if (Howler.ctx.state !== "running") {
      await Howler.ctx.resume();
    }
    this.emitChange();
  }

  setMasterVolume(volume: number): void {
    this.masterVolume = clampVolume(volume);
    Howler.volume(this.masterVolume);
  }

  setMusicVolume(volume: number): void {
    this.musicVolume = clampVolume(volume);
    this.music?.volume(this.musicSourceVolume * this.musicVolume);
  }

  setSfxVolume(volume: number): void {
    this.sfxVolume = clampVolume(volume);
    for (const { sounds, sourceVolume } of this.effects.values()) {
      for (const sound of sounds) sound.volume(sourceVolume * this.sfxVolume);
    }
  }

  setMuted(muted: boolean): void {
    this.muted = muted;
    Howler.mute(muted);
    this.emitChange();
  }

  playMusic(
    state: BackgroundMusicState = BackgroundMusicState.Exploration,
    { volume = 1, fadeInMs = 750 }: MusicOptions = {},
  ): void {
    this.stopMusic();

    const sound = new Howl({
      src: backgroundMusicSources[state],
      loop: true,
      preload: true,
      volume: 0,
      onplay: () => this.emitChange(),
      onplayerror: () => this.emitChange(),
      onstop: () => this.emitChange(),
    });
    const id = sound.play();
    const targetVolume = clampVolume(volume) * this.musicVolume;

    if (fadeInMs > 0) {
      sound.fade(0, targetVolume, fadeInMs, id);
    } else {
      sound.volume(targetVolume, id);
    }

    this.music = sound;
    this.musicState = state;
    this.musicSourceVolume = clampVolume(volume);
    this.emitChange();
  }

  stopMusic(): void {
    this.music?.stop();
    this.music?.unload();
    this.music = null;
    this.musicState = null;
    this.musicSourceVolume = 1;
    this.emitChange();
  }

  isPlayingMusic(state?: BackgroundMusicState): boolean {
    return this.music?.playing() === true && (state === undefined || state === this.musicState);
  }

  registerSfx(name: string, source: AudioSource, { volume = 1, pool = 5 }: SfxOptions = {}): void {
    this.registerSfxSources(name, [source], { volume, pool });
  }

  private registerSfxSources(
    name: string,
    sources: AudioSource[],
    { volume = 1, pool = 5 }: SfxOptions = {},
  ): void {
    this.unregisterSfx(name);
    const sourceVolume = clampVolume(volume);
    this.effects.set(name, {
      sourceVolume,
      sounds: sources.map((source) => new Howl({
        src: source,
        preload: true,
        pool,
        volume: sourceVolume * this.sfxVolume,
      })),
    });
  }

  registerSoundEffect(effect: string, definition: SfxDefinition): void {
    if (!definition.sources.length) return;
    this.registerSfxSources(effect, definition.sources.map(audioUrl), { volume: definition.volume, pool: definition.pool });
  }

  unregisterSfx(name: string): void {
    const effect = this.effects.get(name);
    for (const sound of effect?.sounds ?? []) sound.unload();
    this.effects.delete(name);
  }

  playSfx(name: string): number | undefined {
    const sounds = this.effects.get(name)?.sounds;
    return sounds?.[Math.floor(Math.random() * sounds.length)]?.play();
  }

  dispose(): void {
    this.stopMusic();
    for (const name of this.effects.keys()) this.unregisterSfx(name);
  }
}

export const audio = new AudioManager();

