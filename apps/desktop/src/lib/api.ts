// Thin, typed layer over the Tauri commands. Outside the desktop shell (plain browser, tests)
// there is no engine: calls reject with a clear message instead of returning invented data.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const inDesktop = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export class EngineUnavailable extends Error {
  constructor() {
    super("engine-unavailable");
  }
}

export async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inDesktop) throw new EngineUnavailable();
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : (e as Error)?.message ?? String(e));
  }
}

export function on<T>(event: string, handler: (payload: T) => void): () => void {
  if (!inDesktop) return () => {};
  let un: UnlistenFn | undefined;
  let gone = false;
  listen<T>(event, (e) => handler(e.payload)).then((u) => {
    if (gone) u();
    else un = u;
  });
  return () => {
    gone = true;
    un?.();
  };
}

export async function pickFolder(): Promise<string | null> {
  if (!inDesktop) throw new EngineUnavailable();
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: true, multiple: false });
  return typeof r === "string" ? r : null;
}

export async function pickFile(filters?: { name: string; extensions: string[] }[]): Promise<string | null> {
  if (!inDesktop) throw new EngineUnavailable();
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: false, multiple: false, filters });
  return typeof r === "string" ? r : null;
}

export async function pickSave(defaultPath: string, filters?: { name: string; extensions: string[] }[]): Promise<string | null> {
  if (!inDesktop) throw new EngineUnavailable();
  const { save } = await import("@tauri-apps/plugin-dialog");
  return (await save({ defaultPath, filters })) ?? null;
}

export async function openPath(path: string): Promise<void> {
  if (!inDesktop) throw new EngineUnavailable();
  const { openPath } = await import("@tauri-apps/plugin-opener");
  await openPath(path);
}

export async function revealPath(path: string): Promise<void> {
  if (!inDesktop) throw new EngineUnavailable();
  const { revealItemInDir } = await import("@tauri-apps/plugin-opener");
  await revealItemInDir(path);
}

/// Waits for a background task to finish, forwarding its progress.
export function runTask<R>(
  start: Promise<string>,
  onProgress?: (p: TaskProgress) => void,
): { id: Promise<string>; done: Promise<TaskDone<R>> } {
  let resolve!: (d: TaskDone<R>) => void;
  const done = new Promise<TaskDone<R>>((r) => (resolve = r));
  let taskId: string | null = null;
  const buffered: TaskDone<R>[] = [];
  const offP = on<TaskProgress>("task-progress", (p) => {
    if (p.task === taskId) onProgress?.(p);
  });
  const offD = on<TaskDone<R>>("task-done", (d) => {
    if (taskId === null) buffered.push(d);
    else if (d.task === taskId) finish(d);
  });
  function finish(d: TaskDone<R>) {
    offP();
    offD();
    resolve(d);
  }
  const id = start.then(
    (t) => {
      taskId = t;
      const early = buffered.find((d) => d.task === t);
      if (early) finish(early);
      return t;
    },
    (e) => {
      offP();
      offD();
      throw e;
    },
  );
  return { id, done };
}

// ---------------------------------------------------------------- types

export interface TaskProgress {
  task: string;
  label: string;
  done: number;
  total: number;
  detail?: string | null;
}
export interface TaskDone<R> {
  task: string;
  ok: boolean;
  cancelled: boolean;
  result: R;
  error?: string | null;
}

export interface Volume {
  letter: string;
  label?: string | null;
  filesystem?: string | null;
  total_bytes?: number | null;
  free_bytes?: number | null;
  drive_type: string;
  disk_number?: number | null;
  offset_on_disk?: number | null;
  is_system: boolean;
}
export interface NvmeHealth {
  critical_warning: number;
  temperature_c: number;
  available_spare: number;
  spare_threshold: number;
  percentage_used: number;
  data_read_bytes: number;
  data_written_bytes: number;
  power_on_hours: number;
  power_cycles: number;
  unsafe_shutdowns: number;
  media_errors: number;
  error_log_entries: number;
}
export interface Device {
  index: number;
  path: string;
  size: number;
  sector_size: number;
  vendor?: string | null;
  model?: string | null;
  serial?: string | null;
  revision?: string | null;
  bus: string;
  removable: boolean;
  ssd?: boolean | null;
  trim?: boolean | null;
  failure_predicted?: boolean | null;
  health?: NvmeHealth | null;
  volumes: Volume[];
  contains_system: boolean;
}
export interface Capabilities {
  os: string;
  build?: number | null;
  display_version?: string | null;
  arch: string;
  elevated: boolean;
  support: "tested" | "compatible" | "unverified";
  raw_device_access: boolean;
  notes: string[];
}
export interface SystemInfo {
  capabilities: Capabilities;
  devices: Device[];
  volumes: Volume[];
}
export interface FsInfo {
  kind: string;
  bytes_per_sector: number;
  cluster_size: number;
  total_bytes: number;
  label?: string | null;
  serial?: string | null;
  notes: string[];
}
export interface Partition {
  index: number;
  start_lba: number;
  sector_count: number;
  offset: number;
  length: number;
  type_id: string;
  type_name: string;
  name?: string | null;
  unique_guid?: string | null;
  bootable: boolean;
  filesystem?: FsInfo | null;
}
export interface Analysis {
  label: string;
  kind: string;
  size: number;
  layout: { scheme: string; sector_size: number; source_size: number; disk_guid?: string | null; partitions: Partition[]; warnings: string[] };
}
export interface Session {
  id: number;
  created_unix: number;
  updated_unix: number;
  source: string;
  source_kind: string;
  mode: string;
  status: string;
  progress: number;
  resume_offset: number;
  files_found: number;
  files_recovered: number;
  bytes_scanned: number;
  destination?: string | null;
  options_json: string;
  error?: string | null;
}
export interface FoundItem {
  id: number;
  session_id: number;
  engine: string;
  path: string;
  name: string;
  extension: string;
  category: string;
  size: number;
  deleted: boolean;
  quality: string;
  modified?: number | null;
  payload: string;
}
export interface Stats {
  sessions: number;
  completed_sessions: number;
  files_found: number;
  files_recovered: number;
  bytes_recovered: number;
  last_session_unix?: number | null;
}
export interface RecoveredFile {
  id: number;
  session_id: number;
  item_id?: number | null;
  output: string;
  sha256: string;
  bytes: number;
  at_unix: number;
}
export interface LogEntry {
  id: number;
  session_id?: number | null;
  at_unix: number;
  level: string;
  message: string;
}
export interface ScanProgress {
  session: number;
  phase: string;
  fraction: number;
  position: number;
  total: number;
  found: number;
  bytes_per_second: number;
  hits: number[];
  paused: boolean;
}
export interface ScanDone {
  session: number;
  status: string;
  found: number;
  error?: string | null;
  unreadable: [number, number][];
  warnings: string[];
}
export interface Preview {
  kind: "image" | "text" | "hex";
  mime?: string | null;
  data: string;
  size: number;
  shown: number;
}
export interface DestinationCheck {
  ok: boolean;
  error?: string | null;
  warning?: string | null;
  free_bytes?: number | null;
}
export interface Signature {
  id: string;
  name: string;
  extension: string;
  category: string;
}
export interface AppInfo {
  product: string;
  tagline: string;
  version: string;
  creator: string;
  company: string;
  license: string;
  repository: string;
  data_dir: string;
  plugin_dir: string;
}

export const REPOSITORY_URL = "https://github.com/EnyellValdez/Enyell-Recover";

/** Opens the project page in the default browser (only this repository is allowed). */
export async function openRepository(path = ""): Promise<void> {
  if (!inDesktop) {
    window.open(REPOSITORY_URL + path, "_blank", "noopener");
    return;
  }
  const { openUrl } = await import("@tauri-apps/plugin-opener");
  await openUrl(REPOSITORY_URL + path);
}
