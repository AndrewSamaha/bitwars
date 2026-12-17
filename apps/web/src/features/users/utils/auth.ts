import { cookies } from 'next/headers';
import { redirect } from 'next/navigation';
import { verifyToken } from './jwt';
import { NextResponse } from 'next/server';

type AuthPayload = {
  playerId: string;
  name: string;
  normalizedName: string;
  exp?: number;
  iat?: number;
};

export async function getOptionalAuth(): Promise<AuthPayload | null> {
  const token = (await cookies()).get('player_token')?.value;
  if (!token) return null;

  try {
    const payload = await verifyToken(token);
    if (!payload || typeof payload.playerId !== 'string') return null;
    return payload as AuthPayload;
  } catch {
    return null;
  }
}

export async function requireAuthOrRedirect(redirectTo: string = '/') : Promise<AuthPayload> {
  const token = (await cookies()).get('player_token')?.value;
  if (!token) redirect(redirectTo);

  try {
    const payload = await verifyToken(token);
    if (!payload) redirect(redirectTo);
    return payload as AuthPayload;
  } catch {
    redirect(redirectTo);
  }
}

export async function requireAuthOr401() {
    const token = (await cookies()).get('player_token')?.value;
    if (!token) return {
        auth: null,
        res: NextResponse.json({ error: 'Unauthorized' }, { status: 401 })
    };

    try {
      const payload = await verifyToken(token);
      return {
        auth: payload,
        res: null
      };
    } catch {
      return {
        auth: null,
        res: NextResponse.json({ error: 'Unauthorized' }, { status: 401 })
      };
    }
  }

