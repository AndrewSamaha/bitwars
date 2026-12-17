import { clsx, type ClassValue } from "clsx"
import { twMerge } from "tailwind-merge"

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

export function normalizeString(inputString: string): string {
  let cleanedString = inputString.toLowerCase().trim().replace(/[^a-zA-Z0-9\s]/g, ' ');

  cleanedString = cleanedString.replace(/\s+/g, ' ');

  cleanedString = cleanedString.trim();

  return cleanedString;
}

export function getEnv(name: string, fallback?: string): string {
  const v = process.env[name];
  if (v && v.length > 0) return v;
  if (fallback !== undefined) return fallback;
  throw new Error(`Missing required env var: ${name}`);
}
