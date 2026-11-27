"use client";

import { createContext, useContext, type ReactNode } from "react";

const BattleAccess = createContext(false);

export function BattleNavigation({ enabled, children }: { enabled: boolean; children: ReactNode }) {
  return <BattleAccess.Provider value={enabled}>{children}</BattleAccess.Provider>;
}

export function useBattleEnabled() {
  return useContext(BattleAccess);
}
