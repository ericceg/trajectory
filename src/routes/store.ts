import { invoke } from '@tauri-apps/api/core';
import { create } from 'zustand';
import {
  completed,
  type Bounds,
  type Coord,
  type Edit,
  type Preview,
  type Profile,
  type Region,
  type Selection,
  type Tool
} from './model';

type Draft = Preview | null;
const gradeKey = 'trajectory.hikeLimit';
function readGrade() {
  try {
    const stored = window.localStorage?.getItem(gradeKey);
    if (stored && /^[0-6]$/.test(stored)) return Number(stored);
  } catch {
    /* Preferences may be unavailable in a private webview. */
  }
  return 3;
}

export function saveGrade(hikeLimit: number) {
  if (!Number.isInteger(hikeLimit) || hikeLimit < 0 || hikeLimit > 6) return;
  try {
    window.localStorage?.setItem(gradeKey, String(hikeLimit));
  } catch {
    /* Session only */
  }
  useRoutes.setState({ hikeLimit });
}

export interface Download {
  area: Region;
  running: boolean;
  cancelling: boolean;
  error: string;
}

interface Workspace {
  maker: Draft;
  converter: Draft;
  past: Draft[];
  future: Draft[];
  mode: Tool;
  profile: Profile;
  hikeLimit: number;
  offline: boolean;
  download: Download | null;
  reduced: boolean;
  miles: boolean;
  selection: Selection | null;
  calculating: boolean;
  importing: boolean;
  importError: string;
  error: string;
  failed: Edit | null;
  storage: StorageInfo | null;
  storageError: string;
  regions: Region[];
  fitRequest: number;
  makerView: { center: Coord; zoom: number } | null;
  change: (edit: Edit, manual?: boolean) => Promise<void>;
  cancel: () => void;
  clear: () => void;
  undo: () => void;
  redo: () => void;
  load: (path: string) => Promise<void>;
  unload: () => void;
  openMaker: () => void;
}

export function release(ids: number[]) {
  if (ids.length) void invoke('route_release', { ids }).catch(console.error);
}

function snapshots(state: Workspace) {
  return new Set(
    [state.maker, state.converter, ...state.past, ...state.future].flatMap((item) => (item ? [item.id] : []))
  );
}

// Only preview data travels across IPC. Versions in Rust are immutable, including
// the source file shared by the converter, editor and undo history.
let revision = 0;
let importRevision = 0;
let regionRevision = 0;

// A slow startup list must not replace a newer download. Only retry the same failed
// edit if the draft has not changed while the routing data dialog was open.
export async function updateRegions(request: { action: string; [key: string]: unknown }) {
  const current = ++regionRevision;
  const { failed, error } = useRoutes.getState();
  const retry = error.startsWith('Routing failed') ? failed : null;
  const regions = await invoke<Region[]>('route_regions', { request });
  if (current !== regionRevision) return;
  const { regions: old } = useRoutes.getState();
  useRoutes.setState({ regions });
  const added = regions.find((area) => !old.some((item) => item.id === area.id));
  if (added && retry && useRoutes.getState().failed === retry) {
    await useRoutes.getState().change(retry);
  }
  return added;
}

const reset = { selection: null, calculating: false, error: '', failed: null };

export const useRoutes = create<Workspace>((set, get) => {
  const commit = (maker: Draft) => {
    const state = get();
    const past = [...state.past, state.maker].slice(-80);
    let count = 0;
    for (let i = past.length - 1; i >= 0; i--) {
      count += Math.min(100000, past[i]?.stats.count ?? 0);
      if (count > 800000) {
        past.splice(0, i + 1);
        break;
      }
    }
    set({ ...reset, maker, past, future: [] });
  };
  return {
    ...reset,
    maker: null,
    converter: null,
    past: [],
    future: [],
    mode: 'follow',
    profile: 'foot',
    hikeLimit: readGrade(),
    offline: false,
    download: null,
    reduced: false,
    miles: false,
    importing: false,
    importError: '',
    regions: [],
    storage: null,
    storageError: '',
    makerView: null,
    fitRequest: 0,
    change: async (edit, manual = false) => {
      const current = ++revision;
      const id = get().maker?.id ?? null;
      set({ ...reset, calculating: true });
      try {
        const next = await invoke<Preview>('route_edit', { id, edit, manual, hikeLimit: get().hikeLimit });
        if (current !== revision) {
          release([next.id]);
          return;
        }
        if (!next.stats.count) {
          release([next.id]);
          commit(null);
        } else commit(next);
      } catch (err) {
        if (current === revision) {
          set({ calculating: false, failed: edit, error: err instanceof Error ? err.message : String(err) });
        }
      }
    },
    cancel: () => {
      revision++;
      set(reset);
    },
    clear: () => {
      revision++;
      commit(null);
    },
    undo: () => {
      const { past, maker, future, calculating } = get();
      get().cancel();
      if (!calculating && past.length) {
        set({ maker: past[past.length - 1], past: past.slice(0, -1), future: [maker, ...future] });
      }
    },
    redo: () => {
      const { past, maker, future } = get();
      get().cancel();
      if (future.length) set({ maker: future[0], future: future.slice(1), past: [...past, maker] });
    },
    load: async (path) => {
      const current = ++importRevision;
      set({ importing: true, importError: '' });
      try {
        const converter = await invoke<Preview>('route_import', { path });
        if (current !== importRevision) {
          release([converter.id]);
          return;
        }
        set({ converter, importing: false });
      } catch (err) {
        if (current === importRevision) set({ importing: false, importError: String(err) });
      }
    },
    unload: () => {
      importRevision++;
      set({ converter: null, importError: '', importing: false });
    },
    openMaker: () => {
      revision++;
      commit(get().converter);
      set({ makerView: null, fitRequest: get().fitRequest + 1 });
    }
  };
});

useRoutes.subscribe((state, before) => {
  if (
    state.maker === before.maker &&
    state.converter === before.converter &&
    state.past === before.past &&
    state.future === before.future
  )
    return;
  const live = snapshots(state);
  release([...snapshots(before)].filter((id) => !live.has(id)));
});

export async function removeRegions(ids: string[]) {
  const result = await invoke<{ regions: Region[]; failed: string[] }>('route_remove_regions', { ids });
  ++regionRevision;
  const { download } = useRoutes.getState();
  useRoutes.setState({
    regions: result.regions,
    download: download && result.regions.some((r) => r.id === download.area.id) ? download : null
  });
  return result.failed;
}

export function planArea(bounds: Bounds) {
  return invoke<Region>('route_area', { request: { action: 'preview', bounds } });
}

export function pauseArea() {
  const { download } = useRoutes.getState();
  if (download?.running) useRoutes.setState({ download: { ...download, cancelling: true } });
}

// One native call per durable commit. This task survives navigation and only
// retries a pending route edit if the same draft is still on screen.
export async function downloadArea(
  request: Region | { bounds: Bounds; name: string },
  onCreated?: () => void
) {
  const { download, failed, error } = useRoutes.getState();
  if (download?.running) return;
  const retry = error.startsWith('Routing failed') ? failed : null;
  let area =
    'id' in request
      ? request
      : await invoke<Region>('route_area', { request: { ...request, action: 'create' } });
  onCreated?.();
  const publish = (running: boolean, message = '') => {
    ++regionRevision;
    useRoutes.setState((state) => ({
      regions: [area, ...state.regions.filter((r) => r.id !== area.id)],
      download: { area, running, cancelling: false, error: message }
    }));
  };
  while (completed(area) < area.sections.length) {
    publish(true);
    try {
      area = await invoke<Region>('route_area', { request: { action: 'step', id: area.id } });
    } catch (e) {
      publish(false, String(e));
      return;
    }
    if (useRoutes.getState().download?.cancelling) break;
  }
  publish(false);
  if (completed(area) === area.sections.length && retry && useRoutes.getState().failed === retry) {
    await useRoutes.getState().change(retry);
  }
}

export interface StorageInfo {
  path: string;
  custom: boolean;
  available: boolean;
  writable: boolean;
  freeBytes: number | null;
  usedBytes: number;
  regions: Region[];
  warning: string | null;
}

let storageRevision = 0;

export function applyStorage(storage: StorageInfo) {
  ++storageRevision;
  ++regionRevision;
  useRoutes.setState({ storage, storageError: '', regions: storage.regions, download: null });
}

// Status responses arriving after a write or a folder switch must not
// restore the previous folder's coverage or discard newer sections.
export async function refreshStorage() {
  const version = ++storageRevision;
  const revision = regionRevision;
  try {
    const storage = await invoke<StorageInfo>('map_storage_status');
    if (version !== storageRevision || revision !== regionRevision) return;
    const { regions } = useRoutes.getState();
    const changed = JSON.stringify(storage.regions) !== JSON.stringify(regions);
    useRoutes.setState({ storage, storageError: '', ...(changed ? { regions: storage.regions } : {}) });
  } catch (e) {
    if (version === storageRevision) useRoutes.setState({ storageError: String(e) });
  }
}
