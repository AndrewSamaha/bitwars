import type { ReactNode } from "react";
import { BattleNavigation } from "@/features/content/battle/BattleNavigation";
import { battleConfig } from "@/lib/content/battle/access";

export default function ContentLayout({ children }: { children: ReactNode }) {
  return <BattleNavigation enabled={battleConfig() !== null}>{children}</BattleNavigation>;
}
