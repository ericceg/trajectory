import { useEffect, useRef, useState } from 'react';
import {
  ArrowRightLeft,
  Bike,
  CircleDashed,
  CornerDownLeft,
  Download,
  Footprints,
  Layers,
  LoaderCircle,
  MapPinned,
  Map as LocalMap,
  Mountain,
  Pencil,
  PencilLine,
  Redo2,
  Scan,
  SquareDashed,
  Trash2,
  Undo2,
  X
} from 'lucide-react';
import { MaximizableMapFrame } from '@/components/MaximizableMapFrame';
import { useManagedMapLibre } from '@/lib/useManagedMapLibre';
import { US_DEFAULT_CENTER, US_DEFAULT_ZOOM } from '@/lib/mapStyles';
import { getAccentThemePalette } from '@/lib/theme';
import { useAppStore } from '@/store/useAppStore';
import { useRoutes } from './store';
import { useStorageMonitor } from './MapStorage';
import { profiles, type Profile, type Preview, type Selection, type Coord } from './model';
import { draw, drawCoverage, interactions, locate } from './layers';
import { IconButton, Modal, PlaceSearch, RoutingData, type MapRef } from './Controls';
import { RouteStats } from './Elevation';
import { Difficulty } from './Difficulty';
import { AreaSelection, AreaProgress } from './AreaSelection';
import { useLocalNetwork } from './LocalNetwork';

function PencilTools({ onRegions }: { onRegions: () => void }) {
  const { mode, profile, regions, storage, storageError } = useRoutes();
  const Sport = profile === 'bike' ? Bike : profile === 'hike' ? Mountain : Footprints;
  return (
    <div
      className="rt-float absolute left-3 top-[3.5rem] z-[4] flex items-center gap-1 p-1"
      role="group"
      aria-label="Drawing tools"
    >
      <button
        className="rt-tool"
        aria-pressed={mode === 'follow'}
        title="Follow sidewalks, roads and trails using local OpenStreetMap data"
        onClick={() => useRoutes.setState({ mode: 'follow' })}
      >
        <Pencil /> Follow paths
      </button>
      <button
        className="rt-tool"
        aria-pressed={mode === 'straight'}
        title="Straight line · no snapping or routing data"
        onClick={() => useRoutes.setState({ mode: 'straight' })}
      >
        <PencilLine /> Straight line
      </button>
      <div className="mx-1 h-5 border-l border-border" />
      <label className="flex items-center gap-1.5 px-1 text-xs font-medium">
        <Sport size={16} />
        <select
          aria-label="Routing profile"
          className="bg-transparent py-1.5"
          value={profile}
          onChange={(e) => useRoutes.setState({ profile: e.target.value as Profile })}
        >
          {Object.entries(profiles).map(([key, label]) => (
            <option key={key} value={key}>
              {label}
            </option>
          ))}
        </select>
      </label>
      {profile === 'hike' && <Difficulty />}
      <button
        className="rt-tool"
        onClick={onRegions}
        title="Download, import or manage regional routing data"
      >
        {regions.length ? <MapPinned /> : <Download />} Routing data
        {(storage?.warning || storageError) && (
          <span className="text-amber-600" title={storage?.warning ?? storageError}>
            Storage !
          </span>
        )}
        {regions.length > 0 && (
          <span className="rounded bg-accent/10 px-1 text-accent">{regions.length}</span>
        )}
      </button>
    </div>
  );
}

function HistoryTools({ onClear }: { onClear: () => void }) {
  const { maker, past, future, mode, profile, change, undo, redo, calculating } = useRoutes();
  const disabled = calculating || !maker?.parts.some((p) => p.legs.length > 0);
  return (
    <div className="rt-float absolute right-2.5 top-[6.25rem] z-[3] flex flex-col gap-0.5 p-1">
      <IconButton label="Undo (⌘ / Ctrl Z)" onClick={undo} disabled={!past.length && !calculating}>
        <Undo2 />
      </IconButton>
      <IconButton label="Redo (⌘ / Ctrl Shift Z)" onClick={redo} disabled={!future.length}>
        <Redo2 />
      </IconButton>
      <div className="mx-1 border-t border-border" />
      <IconButton
        label="Reverse route"
        onClick={() => void change({ action: 'reverse' })}
        disabled={disabled}
      >
        <ArrowRightLeft />
      </IconButton>
      <IconButton label="Out and back" onClick={() => void change({ action: 'return' })} disabled={disabled}>
        <CornerDownLeft />
      </IconButton>
      <IconButton
        label="Close loop with current pencil"
        onClick={() => void change({ action: 'close', mode, profile })}
        disabled={disabled}
      >
        <CircleDashed />
      </IconButton>
      <div className="mx-1 border-t border-border" />
      <IconButton label="Clear route" disabled={!maker} onClick={onClear}>
        <Trash2 />
      </IconButton>
    </div>
  );
}

function Inspector({ item, doc }: { item: Selection; doc: Preview }) {
  const { index, part, target } = item;
  const { change, cancel } = useRoutes();
  const leg = doc.parts[part]?.legs[index];
  const [profile, setProfile] = useState(leg?.profile ?? 'foot');
  return (
    <div className="rt-float absolute left-3 top-[6.75rem] z-[4] flex items-center gap-2 px-3 py-1.5 text-xs">
      {target === 'point' ? (
        <>
          <strong>Waypoint {index + 1}</strong>
          <button className="rt-tool" onClick={() => void change({ action: 'delete', index, part })}>
            <Trash2 /> Delete
          </button>
        </>
      ) : (
        <>
          <strong>{leg?.mode === 'original' ? 'Imported geometry' : 'Segment ' + (index + 1)}</strong>
          <select
            className="rt-input !w-auto"
            aria-label="Segment profile"
            value={profile}
            onChange={(e) => setProfile(e.target.value as Profile)}
          >
            {Object.entries(profiles).map(([v, l]) => (
              <option key={v} value={v}>
                {l}
              </option>
            ))}
          </select>
          {profile === 'hike' && <Difficulty />}
          <button
            className="rt-tool"
            aria-pressed={leg?.mode === 'follow'}
            onClick={() => void change({ action: 'change', part, index, mode: 'follow', profile })}
          >
            <Pencil /> Reroute
          </button>
          <button
            className="rt-tool"
            aria-pressed={leg?.mode === 'straight'}
            onClick={() => void change({ action: 'change', part, index, mode: 'straight', profile })}
          >
            <PencilLine /> Straight line
          </button>
        </>
      )}
      <IconButton label="Close selection" onClick={cancel}>
        <X />
      </IconButton>
    </div>
  );
}

function useMapEvents(
  mapRef: MapRef,
  maker: boolean,
  reduced: boolean,
  doc: Preview | null,
  coverage: boolean,
  drawing: boolean,
  offline: boolean
) {
  const regions = useRoutes((s) => s.regions);
  const theme = useAppStore((s) => s.settings?.accentTheme);
  const color = getAccentThemePalette(theme).routeLineHex;
  const selection = useRoutes((s) => (maker ? s.selection : null));
  const fitRequest = useRoutes((s) => s.fitRequest);
  const lastFit = useRef(-1);
  const lastFile = useRef<number>();
  useEffect(() => {
    const map = mapRef.current;
    if (!map || !maker) return;
    const cleanup = drawing ? () => {} : interactions(map);
    const save = () =>
      useRoutes.setState({ makerView: { center: map.getCenter().toArray() as Coord, zoom: map.getZoom() } });
    map.on('moveend', save);
    function key(event: KeyboardEvent) {
      if (
        event.defaultPrevented ||
        document.querySelector('[aria-modal="true"]') ||
        (event.target as HTMLElement)?.closest?.('input,select,textarea,[contenteditable]')
      )
        return;
      const {
        undo,
        redo,
        cancel,
        selection: item,
        calculating,
        error,
        maker: route,
        change
      } = useRoutes.getState();
      if (event.key === 'Escape' && (item || calculating || error)) {
        event.preventDefault();
        cancel();
      }
      if ((event.ctrlKey || event.metaKey) && ['z', 'y'].includes(event.key.toLowerCase())) {
        event.preventDefault();
        if (event.shiftKey || event.key.toLowerCase() === 'y') redo();
        else undo();
      }
      if (event.key === 'Delete' || event.key === 'Backspace') {
        event.preventDefault();
        if (!route || calculating || item?.target === 'leg') return;
        const part = item?.part ?? route.parts.length - 1;
        void change({ action: 'delete', part, index: item?.index ?? route.parts[part].legs.length });
      }
    }
    if (!drawing) window.addEventListener('keydown', key, true);
    return () => {
      cleanup();
      map.off('moveend', save);
      window.removeEventListener('keydown', key, true);
    };
  }, [mapRef, maker, reduced, drawing, offline]);
  useEffect(() => {
    const map = mapRef.current;
    if (!map) return;
    const update = () => {
      draw(map, doc, color, selection);
      if (maker) drawCoverage(map, coverage ? regions : [], color);
      const initial = lastFit.current < 0;
      if (
        (maker && lastFit.current !== fitRequest && (!initial || !useRoutes.getState().makerView)) ||
        (!maker && lastFile.current !== doc?.id)
      )
        locate(map, doc?.bounds ?? null);
      lastFit.current = fitRequest;
      lastFile.current = doc?.id;
    };
    // Raster tile requests can fail offline. The style alone is sufficient to
    // create the vector overlay and enable drawing.
    if (map.getStyle()?.version) update();
    else map.once('style.load', update);
    return () => {
      map.off('style.load', update);
    };
  }, [mapRef, doc, color, selection, reduced, maker, fitRequest, regions, coverage, offline]);
}

export function RouteMap({ maker, onExport }: { maker: boolean; onExport: () => void }) {
  const state = useRoutes();
  const doc = maker ? state.maker : state.converter;
  const { reduced, selection, error, failed, calculating, regions, mode, change } = state;
  const [dialog, setDialog] = useState<'clear' | 'data' | 'draw' | null>(null);
  const [coverage, setCoverage] = useState(false);
  const drawing = maker && dialog === 'draw';
  const offline = maker && state.offline;
  const manage = () => {
    setCoverage(true);
    setDialog('data');
  };
  const initial = useRef(maker ? state.makerView : null);
  const { containerRef, mapRef } = useManagedMapLibre({
    initialCenter: initial.current?.center ?? US_DEFAULT_CENTER,
    initialZoom: initial.current?.zoom ?? US_DEFAULT_ZOOM,
    localOnly: offline,
    reducedComplexity: reduced
  });
  useMapEvents(mapRef, maker, reduced, doc, coverage || drawing, drawing, offline);
  const network = useLocalNetwork(mapRef, regions, offline);
  useStorageMonitor(maker);
  const close = () => setDialog(null);
  return (
    <MaximizableMapFrame
      label={maker ? 'route map' : 'file preview'}
      collapsedHeightClassName="h-full min-h-[440px] overflow-hidden rounded-xl border border-border bg-panel"
      topLeftActions={
        drawing ? null : (
          <>
            {maker && <PlaceSearch mapRef={mapRef} />}
            <div className="rt-float flex">
              <IconButton
                label="Fit entire route"
                onClick={() => mapRef.current && locate(mapRef.current, doc?.bounds ?? null)}
                disabled={!doc}
              >
                <Scan />
              </IconButton>
              <IconButton
                pressed={reduced}
                label="Reduced-complexity map"
                disabled={offline}
                onClick={() => useRoutes.setState({ reduced: !reduced })}
              >
                <Layers />
              </IconButton>
              {maker && (regions.length > 0 || offline) && (
                <IconButton
                  label="Offline roads and trails"
                  pressed={offline}
                  onClick={() => useRoutes.setState({ offline: !offline })}
                >
                  <LocalMap />
                </IconButton>
              )}
              {maker && regions.length > 0 && (
                <IconButton
                  label="Show saved routing coverage"
                  pressed={coverage}
                  onClick={() => setCoverage(!coverage)}
                >
                  <SquareDashed />
                </IconButton>
              )}
            </div>
            {maker && (
              <button
                className="rt-primary !py-1.5 text-xs"
                disabled={!doc || doc.stats.count < 2 || calculating}
                onClick={onExport}
              >
                <Download /> Export
              </button>
            )}
          </>
        )
      }
    >
      <div className="relative h-full w-full">
        <div ref={containerRef} className="h-full w-full" />
        {network}
        {drawing && <AreaSelection mapRef={mapRef} close={close} />}
        {maker && !drawing && (
          <>
            <AreaProgress mapRef={mapRef} />
            <PencilTools onRegions={manage} />
            <HistoryTools onClear={() => setDialog('clear')} />
            {doc && mode === 'follow' && !error && !selection && !regions.length && !calculating && (
              <button
                className="rt-float absolute left-3 top-[6.75rem] z-[4] flex items-center gap-2 px-3 py-2 text-xs font-medium"
                onClick={manage}
              >
                <Download size={15} className="text-accent" /> Add local paths to enable snapping
              </button>
            )}
            {selection && doc && <Inspector key={JSON.stringify(selection)} item={selection} doc={doc} />}
            {calculating && (
              <div className="rt-float rt-status absolute left-3 top-[6.75rem] z-[5] p-2" role="status">
                <LoaderCircle className="animate-spin" /> Calculating…{' '}
                <IconButton label="Cancel calculation" onClick={state.cancel}>
                  <X />
                </IconButton>
              </div>
            )}
            {error && (
              <div
                role="alert"
                className="rt-float absolute left-3 top-[6.75rem] z-[6] max-w-[27rem] p-3 text-sm"
              >
                <div className="flex items-start justify-between gap-2">
                  <p>{error}</p>
                  <IconButton label="Dismiss error" onClick={state.cancel}>
                    <X />
                  </IconButton>
                </div>
                {failed && error.startsWith('Routing failed. Start') && (
                  <p className="mt-1 text-xs text-muted">
                    {doc
                      ? 'Drag the starting waypoint to a path, or add routing data.'
                      : 'Click a different start to try again.'}
                  </p>
                )}
                {failed && (
                  <div className="mt-2 flex flex-wrap gap-2">
                    {/requires T[1-6]/.test(error) && <Difficulty review />}
                    <button className="rt-secondary" onClick={() => void change(failed)}>
                      Retry
                    </button>
                    {error.startsWith('Routing failed') && (
                      <>
                        <button className="rt-secondary" onClick={manage}>
                          Routing data
                        </button>
                        {doc && failed.action !== 'recalculate' && (
                          <button className="rt-primary" onClick={() => void change(failed, true)}>
                            Draw failed legs straight
                          </button>
                        )}
                      </>
                    )}
                  </div>
                )}
              </div>
            )}
            {!doc && (
              <div className="rt-float absolute bottom-7 left-3 z-[3] flex items-center gap-3 px-4 py-3 text-sm">
                <MapPinned className="text-accent" size={20} />
                <div>
                  <p className="font-semibold">Click the map to start</p>
                  <p className="mt-0.5 text-xs text-muted">
                    {mode === 'follow' && !regions.length
                      ? 'Add routing data for sidewalks, roads and trails.'
                      : 'Drag points to move them or drag a line to insert a point.'}
                  </p>
                </div>
                {mode === 'follow' && !regions.length && (
                  <button className="rt-secondary" onClick={manage}>
                    Add area
                  </button>
                )}
              </div>
            )}
            {dialog === 'data' && (
              <RoutingData mapRef={mapRef} close={close} draw={() => setDialog('draw')} />
            )}
            {dialog === 'clear' && (
              <Modal title="Clear this route?" onClose={close}>
                <p className="px-5 py-4 text-sm text-muted">
                  All waypoints and segments will be removed. You can undo this edit.
                </p>
                <div className="flex justify-end gap-2 p-4">
                  <button className="rt-secondary" onClick={close}>
                    Cancel
                  </button>
                  <button
                    className="rt-primary"
                    onClick={() => {
                      state.clear();
                      close();
                    }}
                  >
                    Clear route
                  </button>
                </div>
              </Modal>
            )}
          </>
        )}
        {doc && !drawing && <RouteStats stats={doc.stats} maker={maker} mapRef={mapRef} />}
      </div>
    </MaximizableMapFrame>
  );
}
