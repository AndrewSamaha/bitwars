import React, {
  createContext,
  useContext,
  useMemo,
  useReducer,
  useEffect,
  useRef,
  useState,
  ReactNode,
  Dispatch,
} from "react";

import type { Application, Container } from "pixi.js";
import type { Entity } from "@/features/gamestate/world";
import { appendMessageLog, type MessageLogEntry } from "@/features/hud/messageLog";
import type { TerminalOutputLink } from "@/features/hud/terminal/commands";
export type EntityId = string;

export type CommandHistory = {
  command: string;
  output: string;
  links?: TerminalOutputLink[];
};

export type HUDPanels = {
  minimapOpen: boolean;
  inventoryOpen: boolean;
  productionOpen: boolean;
  techTreeOpen: boolean;
  [k: string]: boolean;
};

export type HUDState = {
  actionRevision: number;
  selectedEntities: EntityId[];
  selectedSet: Set<EntityId>;
  selectedAction:
    | "Assign" | "Escort" | "Sentry" | "Convoy" | "Move" | "Repair" | "Measure"
    | "Collect" | "Build" | "Upgrade" | "Colonize" | "Research" | "SelfDestruct"
    | { kind: "Deliver" | "Transport" | "Resupply"; resourceTypeIds: string[]; donorId?: string }
    | null;
  panels: HUDPanels;
  hoveredEntity: Entity | null;
  tooltip?: string | null;
  isTerminalOpen: boolean;
  isTerminalWide: boolean;
  currentCommand: string;
  commandHistory: CommandHistory[];
  messageLog: MessageLogEntry[];
  app: Application | null;
  camera: Container | null;
};

const defaultState: HUDState = {
  actionRevision: 0,
  selectedEntities: [],
  selectedSet: new Set(),
  selectedAction: null,
  panels: {
    minimapOpen: true,
    inventoryOpen: false,
    productionOpen: false,
    techTreeOpen: false,
  },
  hoveredEntity: null,
  tooltip: null,
  isTerminalOpen: true,
  isTerminalWide: false,
  currentCommand: "",
  commandHistory: [
    { command: "", output: "BitWars Terminal v1.0.0\nType 'help' for available commands.\n" },
  ],
  app: null,
  messageLog: [],
  camera: null,
};

type Action =
  | { type: "SELECT_SET"; ids: EntityId[] }
  | { type: "SELECT_ADD"; ids: EntityId[] }
  | { type: "SELECT_REMOVE"; ids: EntityId[] }
  | { type: "SELECT_CLEAR" }
  | { type: "ACTION_SET"; value: HUDState["selectedAction"] }
  | { type: "PANEL_SET"; key: keyof HUDPanels; value: boolean }
  | { type: "PANEL_TOGGLE"; key: keyof HUDPanels }
  | { type: "HOVER_SET"; entity: Entity | null }
  | { type: "TOOLTIP_SET"; text: string | null }
  | { type: "APP_SET"; app: Application | null }
  | { type: "APP_CLEAR"; app: Application }
  | { type: "CAMERA_SET"; camera: Container | null }
  | { type: "TERMINAL_RESTORE"; open: boolean; wide: boolean }
  | { type: "TERMINAL_SET_OPEN"; open: boolean }
  | { type: "TERMINAL_TOGGLE" }
  | { type: "TERMINAL_TOGGLE_WIDTH" }
  | { type: "TERMINAL_SET_INPUT"; value: string }
  | { type: "TERMINAL_PUSH_HISTORY"; entry: CommandHistory }
  | { type: "MESSAGE_LOG_PUSH"; entry: MessageLogEntry };

function reducer(state: HUDState, action: Action): HUDState {
  switch (action.type) {
    case "SELECT_SET": {
      const unique = dedupe(action.ids);
      return { ...state, selectedEntities: unique, selectedSet: new Set(unique) };
    }
    case "SELECT_ADD": {
      const set = new Set(state.selectedSet);
      action.ids.forEach((id) => set.add(id));
      const arr = state.selectedEntities.concat(action.ids.filter(id => !state.selectedSet.has(id)));
      return { ...state, selectedEntities: arr, selectedSet: set };
    }
    case "SELECT_REMOVE": {
      const remove = new Set(action.ids);
      const arr = state.selectedEntities.filter(id => !remove.has(id));
      return { ...state, selectedEntities: arr, selectedSet: new Set(arr) };
    }
    case "SELECT_CLEAR":
      return { ...state, selectedEntities: [], selectedSet: new Set() };

    case "ACTION_SET":
      return { ...state, selectedAction: action.value, actionRevision: state.actionRevision + 1 };

    case "PANEL_SET":
      return { ...state, panels: { ...state.panels, [action.key]: action.value } };

    case "PANEL_TOGGLE":
      return { ...state, panels: { ...state.panels, [action.key]: !state.panels[action.key] } };

    case "HOVER_SET":
      return { ...state, hoveredEntity: action.entity };

    case "TOOLTIP_SET":
      return { ...state, tooltip: action.text };

    case "TERMINAL_RESTORE":
      return { ...state, isTerminalOpen: action.open, isTerminalWide: action.open && action.wide };

    case "TERMINAL_SET_OPEN":
      return { ...state, isTerminalOpen: action.open, isTerminalWide: action.open ? state.isTerminalWide : false };

    case "TERMINAL_TOGGLE":
      return { ...state, isTerminalOpen: !state.isTerminalOpen, isTerminalWide: false };

    case "TERMINAL_TOGGLE_WIDTH":
      return state.isTerminalOpen ? { ...state, isTerminalWide: !state.isTerminalWide } : state;

    case "TERMINAL_SET_INPUT":
      return { ...state, currentCommand: action.value };

    case "TERMINAL_PUSH_HISTORY":
      return { ...state, commandHistory: [...state.commandHistory, action.entry] };

    case "MESSAGE_LOG_PUSH":
      return { ...state, messageLog: appendMessageLog(state.messageLog, action.entry) };

    case "APP_SET":
      return { ...state, app: action.app };

    case "APP_CLEAR":
      return state.app === action.app ? { ...state, app: null, camera: null, hoveredEntity: null } : state;

    case "CAMERA_SET":
      return { ...state, camera: action.camera };

    default:
      return state;
  }
}

function dedupe(ids: EntityId[]): EntityId[] {
  const set = new Set<EntityId>();
  const out: EntityId[] = [];
  for (const id of ids) {
    if (!set.has(id)) {
      set.add(id);
      out.push(id);
    }
  }
  return out;
}

type HUDContextValue = {
  state: HUDState;
  dispatch: Dispatch<Action>;
  actions: {
    setSelection: (ids: EntityId[]) => void;
    addSelection: (ids: EntityId[]) => void;
    removeSelection: (ids: EntityId[]) => void;
    clearSelection: () => void;
    setSelectedAction: (value: HUDState["selectedAction"]) => void;
    setPanel: (key: keyof HUDPanels, value: boolean) => void;
    togglePanel: (key: keyof HUDPanels) => void;
    setHovered: (entity: Entity | null) => void;
    setTooltip: (text: string | null) => void;
    setTerminalOpen: (open: boolean) => void;
    toggleTerminal: () => void;
    toggleTerminalWidth: () => void;
    setTerminalInput: (value: string) => void;
    pushCommandHistory: (entry: CommandHistory) => void;
    pushMessageLog: (entry: MessageLogEntry) => void;
    setApp: (app: Application | null) => void;
    clearApp: (app: Application) => void;
    setCamera: (camera: Container | null) => void;
  };
  selectors: {
    hasSelection: boolean;
    selectionCount: number;
    isSelected: (id: EntityId) => boolean;
    actionRevision: number;
    selectedAction: HUDState["selectedAction"];
    selectedEntities: EntityId[];
    firstSelectedId: EntityId | null;
    isPanelOpen: (key: keyof HUDPanels) => boolean;
    isTerminalOpen: boolean;
    isTerminalWide: boolean;
    currentCommand: string;
    commandHistory: CommandHistory[];
    camera: Container | null;
    hoveredEntity: Entity | null;
    app: Application | null;
  };
  refs: {
    terminalRef: React.RefObject<HTMLDivElement | null>;
    inputRef: React.RefObject<HTMLInputElement | null>;
  };
};

const HUDContext = createContext<HUDContextValue | null>(null);

type HUDProviderProps = {
  children: ReactNode;
  persistKey?: string;
  persist?: boolean;
};

export function HUDProvider({ children, persistKey = "bitwars:terminal", persist = true }: HUDProviderProps) {
  const [state, dispatch] = useReducer(reducer, defaultState);
  const [terminalRestored, setTerminalRestored] = useState(false);

  const terminalRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (persist) {
      try {
        const saved = JSON.parse(sessionStorage.getItem(persistKey) ?? "null");
        if (saved && typeof saved.isTerminalOpen === "boolean" && typeof saved.isTerminalWide === "boolean") {
          dispatch({
            type: "TERMINAL_RESTORE",
            open: saved.isTerminalOpen,
            wide: saved.isTerminalWide,
          });
        }
      } catch {
      }
    }
    setTerminalRestored(true);
  }, [persist, persistKey]);

  useEffect(() => {
    if (!persist || !terminalRestored) return;
    try {
      sessionStorage.setItem(persistKey, JSON.stringify({
        isTerminalOpen: state.isTerminalOpen,
        isTerminalWide: state.isTerminalWide,
      }));
    } catch {
    }
  }, [state.isTerminalOpen, state.isTerminalWide, terminalRestored, persist, persistKey]);

  const actions = useMemo(
    () => ({
      setSelection: (ids: EntityId[]) => dispatch({ type: "SELECT_SET", ids }),
      addSelection: (ids: EntityId[]) => dispatch({ type: "SELECT_ADD", ids }),
      removeSelection: (ids: EntityId[]) => dispatch({ type: "SELECT_REMOVE", ids }),
      clearSelection: () => dispatch({ type: "SELECT_CLEAR" }),
      setSelectedAction: (value: HUDState["selectedAction"]) => dispatch({ type: "ACTION_SET", value }),

      setPanel: (key: keyof HUDPanels, value: boolean) => dispatch({ type: "PANEL_SET", key, value }),
      togglePanel: (key: keyof HUDPanels) => dispatch({ type: "PANEL_TOGGLE", key }),

      setHovered: (entity: Entity | null) => dispatch({ type: "HOVER_SET", entity }),
      setTooltip: (text: string | null) => dispatch({ type: "TOOLTIP_SET", text }),
      setApp: (app: Application | null) => dispatch({ type: "APP_SET", app }),
      clearApp: (app: Application) => dispatch({ type: "APP_CLEAR", app }),
      setCamera: (camera: Container | null) => dispatch({ type: "CAMERA_SET", camera }),

      setTerminalOpen: (open: boolean) => dispatch({ type: "TERMINAL_SET_OPEN", open }),
      toggleTerminal: () => dispatch({ type: "TERMINAL_TOGGLE" }),
      toggleTerminalWidth: () => dispatch({ type: "TERMINAL_TOGGLE_WIDTH" }),
      setTerminalInput: (value: string) => dispatch({ type: "TERMINAL_SET_INPUT", value }),
      pushCommandHistory: (entry: CommandHistory) => dispatch({ type: "TERMINAL_PUSH_HISTORY", entry }),
      pushMessageLog: (entry: MessageLogEntry) => dispatch({ type: "MESSAGE_LOG_PUSH", entry }),
    }),
    []
  );

  const selectors = useMemo(
    () => ({
      hasSelection: state.selectedEntities.length > 0,
      selectionCount: state.selectedEntities.length,
      isSelected: (id: EntityId) => state.selectedSet.has(id),
      actionRevision: state.actionRevision,
      selectedAction: state.selectedAction,
      selectedEntities: state.selectedEntities,
      firstSelectedId: state.selectedEntities.length > 0 ? state.selectedEntities[0]! : null,
      isPanelOpen: (key: keyof HUDPanels) => !!state.panels[key],
      isTerminalOpen: state.isTerminalOpen,
      isTerminalWide: state.isTerminalWide,
      currentCommand: state.currentCommand,
      commandHistory: state.commandHistory,
      hoveredEntity: state.hoveredEntity,
      app: state.app,
      camera: state.camera,
    }),
    [
      state.selectedEntities.length,
      state.selectedSet,
      state.selectedAction,
      state.actionRevision,
      state.selectedEntities,
      state.panels,
      state.isTerminalOpen,
      state.isTerminalWide,
      state.currentCommand,
      state.commandHistory,
      state.hoveredEntity,
      state.app,
      state.camera
    ]
  );

  const value = useMemo<HUDContextValue>(
    () => ({ state, dispatch, actions, selectors, refs: { terminalRef, inputRef } }),
    [state, actions, selectors]
  );

  return <HUDContext.Provider value={value}>{children}</HUDContext.Provider>;
}

export function useHUD() {
  const ctx = useContext(HUDContext);
  if (!ctx) {
    throw new Error("useHUD must be used within a HUDProvider");
  }
  return ctx;
}

