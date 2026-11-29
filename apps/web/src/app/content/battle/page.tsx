import { notFound } from "next/navigation";
import BattleEditor from "@/features/content/battle/BattleEditor";
import { battleConfig } from "@/lib/content/battle/access";

export default function BattlePage() {
  if (!battleConfig()) notFound();
  return <BattleEditor />;
}
