"use client";

import React from "react";
import { hudKeys, type EntityActionId } from "@/features/input-actions";

export type ActionDef = { id: EntityActionId; name: string; enabled?: boolean };

export type AvailableActionProps = {
  action: ActionDef;
  active?: boolean;
  onActivate?: (id: EntityActionId) => void;
};

export default function AvailableAction({ action, active = false, onActivate }: AvailableActionProps) {
  const { id, name, enabled = true } = action;
  const keyHint = hudKeys.entity[id].toUpperCase();
  const base = "px-2 py-1 rounded text-xs select-none cursor-pointer border";
  const activeCls = "bg-primary text-primary-foreground border-primary";
  const inactiveCls = enabled ? "bg-muted hover:bg-accent border-border" : "bg-muted/50 text-muted-foreground border-border cursor-not-allowed";

  return (
    <div
      className={`${base} ${active ? activeCls : inactiveCls}`}
      onClick={() => enabled && onActivate?.(id)}
      role="button"
      aria-pressed={active}
      title={active ? `${name} (selected)` : `Press '${keyHint}' to ${name}`}
    >
      <span className="font-mono">[{keyHint}]</span>
      <span className="ml-1 capitalize">{name}</span>
    </div>
  );
}
