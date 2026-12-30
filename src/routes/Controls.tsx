import { useEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { Download, FileUp, SquareDashed, LocateFixed, LoaderCircle, Search, Trash2, X } from 'lucide-react';
import type { Map as MapLibre } from 'maplibre-gl';
import { downloadArea, removeRegions, updateRegions, useRoutes } from './store';
import { areaBounds, completed, endpoint, formatBytes, recoveredBytes, type Coord } from './model';
import { locate } from './layers';
import { MapStorage } from './MapStorage';

export type MapRef = RefObject<MapLibre>;
export function IconButton({
  label,
  onClick,
  disabled,
  children,
  pressed
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
  pressed?: boolean;
}) {
  return (
    <button
      type="button"
      className="rt-icon"
      title={label}
      aria-label={label}
      aria-pressed={pressed}
      disabled={disabled}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

export function Modal({
  children,
  onClose,
  title,
  wide = false,
  locked = false,
  overMap = false
}: {
  children: ReactNode;
  onClose: () => void;
  title: string;
  wide?: boolean;
  locked?: boolean;
  overMap?: boolean;
}) {
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    box.current?.focus();
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        if (!locked) close.current();
      }
      if (e.key === 'Tab' && box.current) {
        const items = Array.from(
          box.current.querySelectorAll<HTMLElement>(
            'button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),summary'
          )
        ).filter((el) => el.getClientRects().length);
        if (!items.length) return;
        const index = items.indexOf(document.activeElement as HTMLElement);
        if (index < 0 || (e.shiftKey ? index === 0 : index === items.length - 1)) {
          e.preventDefault();
          items[e.shiftKey ? items.length - 1 : 0].focus();
        }
      }
    };
    window.addEventListener('keydown', key, true);
    return () => {
      window.removeEventListener('keydown', key, true);
      previous?.focus();
    };
  }, [locked]);
  return createPortal(
    <div
      className={
        'rt fixed inset-0 z-[80] grid items-center p-6 ' +
        (overMap ? 'justify-items-start bg-black/10' : 'justify-items-center bg-black/45 backdrop-blur-sm')
      }
      onMouseDown={(e) => {
        if (!locked && e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        ref={box}
        tabIndex={-1}
        className={
          'flex max-h-[90vh] w-full flex-col rounded-xl border border-border bg-panel shadow-card outline-none ' +
          (wide ? 'max-w-3xl' : 'max-w-md')
        }
      >
        <div className="flex items-center justify-between border-b border-border px-5 py-3">
          <h3 className="text-lg font-semibold">{title}</h3>
          <IconButton disabled={locked} label="Close dialog" onClick={onClose}>
            <X />
          </IconButton>
        </div>
        {children}
      </div>
    </div>,
    document.body
  );
}

export function RoutingData({
  mapRef,
  close,
  draw
}: {
  mapRef: MapRef;
  close: () => void;
  draw: () => void;
}) {
  const regions = useRoutes((s) => s.regions);
  const { failed, maker, error: routingError } = useRoutes.getState();
  const retry = routingError.startsWith('Routing failed') ? failed : null;
  const [area] = useState(() => {
    const center = mapRef.current!.getCenter().wrap().toArray() as Coord;
    if (!retry || !('xy' in retry)) return { center, km: '3' };
    if (!maker || retry.action !== 'add') return { center: retry.xy, km: '3' };
    const [x, y] = endpoint(maker.parts[maker.parts.length - 1]);
    const [lng, lat] = retry.xy;
    const span = Math.max(Math.abs(lng - x) * Math.cos((y * Math.PI) / 180), Math.abs(lat - y)) * 111.2;
    if (span > 9) {
      const target: Coord = routingError.startsWith('Routing failed. Start') ? [x, y] : retry.xy;
      return { center: target, km: '10' };
    }
    const midpoint: Coord = [(x + lng) / 2, (y + lat) / 2];
    return { center: midpoint, km: String([3, 5, 10].find((size) => size >= span + 1)) };
  });
  const { center } = area;
  const [km, setKm] = useState(area.km);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [selected, setSelected] = useState<Set<string> | null>(null);
  const [confirm, setConfirm] = useState<Set<string> | null>(null);
  const downloading = useRoutes((s) => s.download?.running);
  const offline = useRoutes((s) => s.offline);
  const [storageOpen, setStorageOpen] = useState(false);
  const storage = useRoutes((s) => s.storage);
  const storageError = useRoutes((s) => s.storageError);
  const locked = !!busy || !!downloading || !storage?.writable;
  const managing = !!selected;
  const remove = async (ids: Set<string>) => {
    setBusy('remove');
    setError('');
    try {
      const failed = await removeRegions([...ids]);
      setSelected(null);
      if (failed.length) setError('Could not fully remove ' + failed.join(' · '));
    } catch (e) {
      setError(String(e));
    } finally {
      setConfirm(null);
      setBusy('');
    }
  };
  const run = async (action: 'import' | 'download') => {
    setBusy(action);
    setError('');
    try {
      const path =
        action === 'import'
          ? await open({
              multiple: false,
              filters: [{ name: 'OpenStreetMap XML', extensions: ['osm', 'xml'] }]
            })
          : undefined;
      if (path === null) return;
      const added = await updateRegions({ action, center, km: Number(km), path });
      if (added) {
        if (mapRef.current && (!retry || !maker)) locate(mapRef.current, areaBounds(added), true);
        close();
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy('');
    }
  };
  if (storageOpen) return <MapStorage close={() => setStorageOpen(false)} />;
  if (confirm)
    return (
      <Modal
        title={managing ? 'Delete selected areas?' : 'Remove saved area?'}
        locked={!!busy}
        onClose={() => setConfirm(null)}
      >
        <div className="space-y-3 p-5 text-sm">
          <p className="break-words font-semibold">
            {confirm.size === 1
              ? regions.find((a) => confirm.has(a.id))?.name
              : confirm.size + ' saved areas'}
          </p>
          <p>
            Remove {formatBytes(recoveredBytes(regions, confirm))} of local routing data? Original files,
            shared sections and your route will be kept.
          </p>
          <div className="flex justify-end gap-2">
            <button className="rt-secondary" disabled={!!busy} onClick={() => setConfirm(null)}>
              Cancel
            </button>
            <button className="rt-danger" disabled={locked} onClick={() => void remove(confirm)}>
              {busy
                ? 'Removing…'
                : managing
                  ? 'Delete ' + confirm.size + (confirm.size === 1 ? ' area' : ' areas')
                  : 'Remove copy'}
            </button>
          </div>
        </div>
      </Modal>
    );
  return (
    <Modal
      title="Routing data"
      onClose={() => (managing ? setSelected(null) : close())}
      locked={!!busy}
      overMap
    >
      <div className="space-y-4 overflow-auto p-5">
        {!managing && (
          <>
            <div>
              <div className="flex items-center justify-between gap-2">
                <button className="rt-secondary" disabled={!!busy} onClick={() => setStorageOpen(true)}>
                  Map Storage
                </button>
                <span className="truncate text-xs text-muted">
                  {storage
                    ? storage.available
                      ? storage.writable
                        ? storage.custom
                          ? 'Custom folder'
                          : 'Default folder'
                        : 'Read-only'
                      : 'Unavailable'
                    : 'Checking storage…'}
                </span>
              </div>
              {(storage?.warning || storageError) && (
                <button className="rt-error mt-2 block w-full text-left" onClick={() => setStorageOpen(true)}>
                  {storage?.warning || storageError} Open Map Storage
                </button>
              )}
            </div>
            <p className="text-sm text-muted">
              Download local sidewalks, crossings, roads and trails or import OpenStreetMap XML up to 128 MB.
              Routing and the local path layer work offline.
            </p>
            <div className="rounded-lg border border-border bg-bg p-3">
              <div className="mb-3 flex items-center gap-2 text-xs font-medium">
                <LocateFixed size={16} /> {center[1].toFixed(5)}, {center[0].toFixed(5)}
              </div>
              <div className="flex gap-2">
                <select
                  aria-label="Area width"
                  className="rt-input flex-1"
                  value={km}
                  onChange={(e) => setKm(e.target.value)}
                >
                  {[1, 3, 5, 10].map((n) => (
                    <option key={n} value={n}>
                      {n} × {n} km
                    </option>
                  ))}
                </select>
                <button className="rt-primary" disabled={locked} onClick={() => void run('download')}>
                  <Download /> {retry ? 'Download & retry' : 'Download'}
                </button>
              </div>
              <button className="rt-secondary mt-2 w-full" disabled={locked} onClick={draw}>
                <SquareDashed /> Draw area on map
              </button>
            </div>
            <button className="rt-secondary w-full" disabled={locked} onClick={() => void run('import')}>
              <FileUp /> Import .osm or .xml{retry && ' & retry'}
            </button>
            {(regions.length > 0 || offline) && (
              <label className="flex cursor-pointer items-start gap-2 text-xs">
                <input
                  type="checkbox"
                  className="mt-0.5"
                  checked={offline}
                  onChange={() => useRoutes.setState({ offline: !offline })}
                />
                <span>
                  <strong>Offline roads and trails</strong>
                  <span className="mt-1 block text-muted">
                    Draw saved paths locally. No background tiles, terrain or labels.
                  </span>
                </span>
              </label>
            )}
            {busy && (
              <p className="rt-status">
                <LoaderCircle className="animate-spin" />{' '}
                {busy === 'download' ? 'Downloading and checking roads…' : 'Updating routing data…'}
              </p>
            )}
            {downloading && (
              <p role="status" className="rt-status">
                Download in progress. Close this window to see progress or stop.
              </p>
            )}
          </>
        )}
        {error && (
          <p role="alert" className="rt-error break-words">
            {error}
          </p>
        )}
        {regions.length > 0 && (
          <div>
            <div className="mb-1 flex items-center justify-between">
              <h4 className="text-sm font-semibold">
                Saved areas <span className="font-normal text-muted">· {regions.length}</span>
              </h4>
              <button
                className="rt-tool text-accent"
                disabled={locked}
                onClick={() => setSelected(managing ? null : new Set())}
              >
                {managing ? 'Cancel' : 'Select'}
              </button>
            </div>
            {selected ? (
              <div className="mb-2 space-y-2">
                <div className="flex items-center justify-between gap-2 text-xs">
                  <button
                    className="rt-secondary"
                    disabled={!regions.length}
                    onClick={() => setSelected(new Set(regions.map((a) => a.id)))}
                  >
                    Select all
                  </button>
                  <button
                    className="rt-tool"
                    disabled={!selected.size}
                    onClick={() => setSelected(new Set())}
                  >
                    Deselect all
                  </button>
                </div>
                <div className="flex items-center justify-between gap-2">
                  <div className="text-xs" aria-live="polite">
                    <strong>{selected.size} selected</strong>
                    <p className="text-muted">{formatBytes(recoveredBytes(regions, selected))} to recover</p>
                  </div>
                  <button
                    className="rt-danger"
                    disabled={!selected.size || locked}
                    onClick={() => setConfirm(selected)}
                  >
                    <Trash2 size={15} /> Delete selected
                  </button>
                </div>
              </div>
            ) : (
              <p className="mb-2 text-xs text-muted">
                Click to frame an area. Solid outlines show downloaded coverage. Dashed outlines show imported
                extents. Paths may have gaps.
              </p>
            )}
            <div className={managing ? 'max-h-[48vh] overflow-auto' : 'max-h-56 overflow-auto'}>
              {regions.map((region) => {
                const done = completed(region);
                const partial = done < region.sections.length;
                const name = (
                  <span className="min-w-0 flex-1 truncate" title={region.name}>
                    {region.name}
                    {region.grouped && (
                      <span className="ml-1 text-xs text-muted">
                        · {done}/{region.sections.length}
                      </span>
                    )}
                  </span>
                );
                if (selected)
                  return (
                    <label
                      key={region.id}
                      className={
                        'rt-area-row cursor-pointer ' + (selected.has(region.id) ? 'bg-accent/10' : '')
                      }
                    >
                      <input
                        type="checkbox"
                        aria-label={region.name}
                        checked={selected.has(region.id)}
                        onChange={() => {
                          const next = new Set(selected);
                          if (next.has(region.id)) next.delete(region.id);
                          else next.add(region.id);
                          setSelected(next);
                        }}
                      />
                      {name}
                    </label>
                  );
                return (
                  <div key={region.id} className="rt-area-row">
                    <button
                      disabled={!!busy}
                      title="Show on map"
                      className="flex min-w-0 flex-1 text-left hover:text-accent"
                      onClick={() => {
                        if (mapRef.current) locate(mapRef.current, areaBounds(region), true);
                        close();
                      }}
                    >
                      {name}
                    </button>
                    {partial && (
                      <button
                        className="rt-tool text-accent"
                        disabled={locked}
                        onClick={() => {
                          void downloadArea(region);
                          close();
                        }}
                      >
                        Resume
                      </button>
                    )}
                    <IconButton
                      disabled={locked}
                      label="Remove saved area"
                      onClick={() => setConfirm(new Set([region.id]))}
                    >
                      <Trash2 />
                    </IconButton>
                  </div>
                );
              })}
            </div>
          </div>
        )}
        {!managing && (
          <div className="space-y-2 text-xs leading-relaxed text-muted">
            <p>
              Map tiles need internet. Place searches go to Nominatim. Downloads send only the requested area
              to Overpass. Routing and file conversion run on your device.
            </p>
            <p>
              Walk / Run prefers mapped sidewalks. Where only a street has sidewalk tags, its centerline
              represents the sidewalk. Check local signs and conditions. Fixed endpoints can include short
              links to nearby paths.
            </p>
            <p>© OpenStreetMap contributors · ODbL 1.0</p>
          </div>
        )}
      </div>
    </Modal>
  );
}

interface Place {
  display_name: string;
  lon: string;
  lat: string;
}
export function PlaceSearch({ mapRef }: { mapRef: MapRef }) {
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<Place[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const request = useRef(0);
  const dismiss = () => {
    request.current++;
    setBusy(false);
    setResults([]);
    setError('');
  };
  const show = (center: Coord) => {
    mapRef.current?.flyTo({ center, zoom: 14, duration: 650 });
    dismiss();
  };
  const search = async () => {
    const m = query.match(/^\s*(-?\d+(?:\.\d+)?)\s*,\s*(-?\d+(?:\.\d+)?)\s*$/);
    if (m) {
      if (Math.abs(+m[1]) > 90 || Math.abs(+m[2]) > 180) {
        setError('Check latitude and longitude.');
        return;
      }
      show([+m[2], +m[1]]);
      return;
    }
    const id = ++request.current;
    setBusy(true);
    setError('');
    setResults([]);
    try {
      const next = await invoke<Place[]>('route_search', { query: query.trim() });
      if (id !== request.current) return;
      setResults(next);
      if (!next.length) setError('No places found. Try another name.');
    } catch (e) {
      if (id === request.current) setError(String(e));
    } finally {
      if (id === request.current) setBusy(false);
    }
  };
  return (
    <form
      className="relative flex w-56 items-center rounded-md border border-border bg-panel shadow-sm"
      onSubmit={(e) => {
        e.preventDefault();
        void search();
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          dismiss();
          setQuery('');
        }
      }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) dismiss();
      }}
    >
      <input
        className="min-w-0 flex-1 bg-transparent px-3 py-1.5 text-xs outline-none"
        type="search"
        aria-label="Search for a place or coordinates"
        placeholder="Place or latitude, longitude"
        title="Press Enter to search with Nominatim. Coordinates work offline."
        value={query}
        onChange={(e) => {
          dismiss();
          setQuery(e.target.value);
        }}
      />
      <button type="submit" disabled={busy || !query.trim()} className="rt-icon" aria-label="Search places">
        {busy ? <LoaderCircle className="animate-spin" /> : <Search />}
      </button>
      {(results.length > 0 || error) && (
        <div className="rt-float absolute left-0 top-full z-30 mt-1 w-72 p-1 text-xs">
          {error && (
            <p role="alert" className="p-2">
              {error}
            </p>
          )}
          {results.map((r, i) => (
            <button
              type="button"
              key={i}
              className="block w-full rounded-md p-2 text-left hover:bg-bg"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                setQuery(r.display_name);
                show([+r.lon, +r.lat]);
              }}
            >
              {r.display_name}
            </button>
          ))}
          <p className="p-2 text-muted">Nominatim · © OpenStreetMap contributors</p>
        </div>
      )}
    </form>
  );
}
