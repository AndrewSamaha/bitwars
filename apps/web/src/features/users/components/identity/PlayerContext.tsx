'use client';

import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { PlayerSchema, type Player } from '@/features/users/schema/player/player';

type PlayerContextValue = {
  player: Player | null;
  loading: boolean;
  error: string | null;
  refresh: (opts?: { signal?: AbortSignal }) => Promise<Player | null>;
  setPlayer: (p: Player | null) => void;
};

const PlayerContext = createContext<PlayerContextValue | undefined>(undefined);

type PlayerProviderProps = {
  children: React.ReactNode;

  initialPlayer?: unknown;

  meEndpoint?: string;

  pollMs?: number;
};

export function PlayerProvider({
  children,
  initialPlayer,
  meEndpoint = '/api/players/me',
  pollMs = 0,
}: PlayerProviderProps) {
  const parsed = useMemo(() => PlayerSchema.safeParse(initialPlayer), [initialPlayer]);
  const hasInitialValue = initialPlayer !== undefined;
  const [player, setPlayer] = useState<Player | null>(parsed.success ? parsed.data : null);
  const [loading, setLoading] = useState<boolean>(!hasInitialValue);
  const [error, setError] = useState<string | null>(null);

  const endpointRef = useRef(meEndpoint);
  endpointRef.current = meEndpoint;

  const refresh = useCallback(async (opts?: { signal?: AbortSignal }) => {
    setError(null);
    setLoading(true);
    try {
      const res = await fetch(endpointRef.current, {
        method: 'GET',
        headers: { 'Accept': 'application/json' },
        cache: 'no-store',
        signal: opts?.signal,
      });

      if (res.status === 204 || res.status === 404) {
        console.log('[PlayerContext] /me returned', res.status, '-> setPlayer(null)');
        setPlayer(null);
        setLoading(false);
        return null;
      }

      if (!res.ok) {
        console.log('[PlayerContext] /me non-ok', { status: res.status });
        throw new Error(`Fetch failed (${res.status})`);
      }

      const data = await res.json();
      const check = PlayerSchema.safeParse(data);
      if (!check.success) {
        throw new Error('Invalid player payload');
      }

      console.log('[PlayerContext] /me success', { id: check.data.id });
      setPlayer(check.data);
      setLoading(false);
      return check.data;
    } catch (e: any) {
      if (e?.name === 'AbortError') {
      } else {
        console.log('[PlayerContext] /me fetch failed', e?.message ?? e);
        setError(e?.message ?? 'Failed to load player');
      }
      setLoading(false);
      return null;
    }
  }, []);

  useEffect(() => {
    if (hasInitialValue) return;
    const ctrl = new AbortController();
    refresh({ signal: ctrl.signal });
    return () => ctrl.abort();
  }, [hasInitialValue, refresh]);

  useEffect(() => {
    if (!pollMs) return;
    let cancelled = false;

    const tick = async () => {
      if (cancelled) return;
      await refresh();
      if (cancelled) return;
      timer = window.setTimeout(tick, pollMs);
    };

    let timer = window.setTimeout(tick, pollMs);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [pollMs, refresh]);

  const value = useMemo<PlayerContextValue>(
    () => ({ player, loading, error, refresh, setPlayer }),
    [player, loading, error, refresh]
  );

  return <PlayerContext.Provider value={value}>{children}</PlayerContext.Provider>;
}

export function usePlayer() {
  const ctx = useContext(PlayerContext);
  if (!ctx) throw new Error('usePlayer must be used within a PlayerProvider');
  return ctx;
}

export function useRequiredPlayer() {
  const ctx = usePlayer();
  if (!ctx.player) throw new Error('No player in context');
  return ctx.player;
}

export function useCurrentPlayerId(): string | null {
  const ctx = usePlayer();
  return ctx.player?.id ?? null;
}

