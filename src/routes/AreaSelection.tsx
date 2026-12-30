import { useEffect, useRef, useState } from 'react';
import { Download, Hand, Move, SquareDashed, X } from 'lucide-react';
import { IconButton, Modal, type MapRef } from './Controls';
import { completed, dimensions, formatBytes, rectangle, type Bounds, type Coord, type Region } from './model';
import { downloadArea, pauseArea, planArea, useRoutes } from './store';
import { locate } from './layers';

const describe = (bounds: Bounds) => {
  const { width, height, area } = dimensions(bounds);
  return (
    width.toFixed(2) +
    ' × ' +
    height.toFixed(2) +
    ' km · ' +
    area.toLocaleString(undefined, { maximumFractionDigits: 2 }) +
    ' km²'
  );
};

function Review({ bounds, close, back }: { bounds: Bounds; close: () => void; back: () => void }) {
  const [[w, s], [e, n]] = bounds;
  const [name, setName] = useState(((s + n) / 2).toFixed(4) + ', ' + ((w + e) / 2).toFixed(4));
  const [plan, setPlan] = useState<Region | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let current = true;
    void planArea(bounds)
      .then((r) => {
        if (current) setPlan(r);
      })
      .catch((e) => {
        if (current) setError(String(e));
      });
    return () => {
      current = false;
    };
  }, [bounds]);
  const start = async () => {
    setBusy(true);
    setError('');
    try {
      await downloadArea({ name, bounds }, close);
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };
  const missing = plan?.sections.filter((s) => !s.source) ?? [];
  const km = missing.reduce((acc, cell) => acc + dimensions(cell.bounds).area, 0);
  return (
    <Modal title="Review download" onClose={back} locked={busy}>
      <div className="space-y-3 overflow-auto p-5 text-sm">
        <label className="rt-label">
          Saved area name
          <input className="rt-input" maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        <div className="space-y-1 rounded-lg border border-border bg-bg p-3">
          <strong>{describe(bounds)}</strong>
          {plan && (
            <>
              <p>
                {plan.sections.length} sections · {completed(plan)} reused · {missing.length} to download
              </p>
              {missing.length > 0 && (
                <p className="text-xs text-muted">
                  Rough XML estimate {formatBytes(km * 12000)} – {formatBytes(km * 100000)}. Dense cities can
                  be much larger.
                </p>
              )}
            </>
          )}
        </div>
        <p>
          Includes offline routing and a local road and trail layer. Background tiles, labels and place search
          still need internet.
        </p>
        {missing.length > 0 && (
          <p className="text-xs leading-relaxed text-muted">
            Only the section bounds go to Overpass. Public requests run one at a time with pauses. Large
            selections may take several minutes or need resuming on another day. Saved sections are kept.
          </p>
        )}
        {error && (
          <p role="alert" className="rt-error">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2 pt-1">
          <button className="rt-secondary" onClick={back} disabled={busy}>
            Adjust area
          </button>
          <button
            className="rt-primary"
            onClick={() => void start()}
            disabled={busy || !plan || !name.trim()}
          >
            <Download /> Download selected area
          </button>
        </div>
      </div>
    </Modal>
  );
}

type Drag = { anchor: Coord; moving?: Bounds };
export function AreaSelection({ mapRef, close }: { mapRef: MapRef; close: () => void }) {
  const [bounds, setBounds] = useState<Bounds | null>(null);
  const [square, setSquare] = useState(false);
  const [pan, setPan] = useState(false);
  const [review, setReview] = useState(false);
  const drag = useRef<Drag | null>(null);
  const [, redraw] = useState(0);
  const map = mapRef.current!;
  const exit = useRef(close);
  exit.current = close;
  const at = (event: MouseEvent): Coord => {
    const box = map.getCanvas().getBoundingClientRect();
    return map
      .unproject([event.clientX - box.left, event.clientY - box.top])
      .wrap()
      .toArray() as Coord;
  };
  useEffect(() => {
    const canvas = map.getCanvas();
    canvas.setAttribute('aria-label', 'Select a routing area. Drag to draw or use Pan to move the map.');
    canvas.style.cursor = pan ? 'grab' : 'crosshair';
    const refresh = () => redraw((x) => x + 1);
    function begin(e: MouseEvent) {
      if (pan || review || e.button !== 0 || e.target !== canvas) return;
      map.stop();
      e.preventDefault();
      e.stopPropagation();
      drag.current = { anchor: at(e) };
    }
    function move(e: MouseEvent) {
      if (!drag.current) return;
      const { moving, anchor } = drag.current;
      const point = at(e);
      if (moving) {
        const [x, y] = [point[0] - anchor[0], point[1] - anchor[1]];
        const shifted = moving.map(([lng, lat]) => [lng + x, lat + y]) as Bounds;
        setBounds(rectangle(shifted[0], shifted[1], square));
      } else setBounds(rectangle(anchor, point, square));
    }
    function end() {
      drag.current = null;
    }
    function key(e: KeyboardEvent) {
      if (e.key === 'Escape' && !review) {
        e.preventDefault();
        exit.current();
      }
    }
    map.on('move', refresh);
    map.on('resize', refresh);
    map.getContainer().addEventListener('mousedown', begin, true);
    window.addEventListener('mousemove', move);
    window.addEventListener('mouseup', end);
    window.addEventListener('blur', end);
    window.addEventListener('keydown', key, true);
    return () => {
      end();
      map.off('move', refresh);
      map.off('resize', refresh);
      map.getContainer().removeEventListener('mousedown', begin, true);
      window.removeEventListener('mousemove', move);
      window.removeEventListener('mouseup', end);
      window.removeEventListener('blur', end);
      window.removeEventListener('keydown', key, true);
      canvas.style.cursor = '';
    };
  }, [map, pan, review, square]);

  function box(b: Bounds) {
    const [[w, s], [e, n]] = b;
    const sw = map.project([w, s]);
    const ne = map.project([e, n]);
    const corners: [string, Coord, string, string][] = [
      ['northwest', [e, s], '0%', '0%'],
      ['northeast', [w, s], '100%', '0%'],
      ['southwest', [e, n], '0%', '100%'],
      ['southeast', [w, n], '100%', '100%']
    ];
    return (
      <div
        className="rt-bounds pointer-events-none absolute z-[3] border-2 border-accent bg-accent/20 ring-1 ring-white"
        style={{ left: sw.x, top: ne.y, width: ne.x - sw.x, height: sw.y - ne.y }}
      >
        {corners.map(([label, anchor, left, top]) => (
          <button
            key={label}
            aria-label={'Resize ' + label}
            className="rt-handle"
            style={{ left, top, cursor: left === top ? 'nwse-resize' : 'nesw-resize' }}
            onMouseDown={(event) => {
              event.preventDefault();
              drag.current = { anchor };
            }}
          />
        ))}
        <button
          aria-label="Move selection"
          className="rt-handle left-1/2 top-1/2 !h-8 !w-8 !cursor-move"
          onMouseDown={(event) => {
            event.preventDefault();
            drag.current = { anchor: at(event.nativeEvent), moving: b };
          }}
        >
          <Move size={16} />
        </button>
      </div>
    );
  }

  return (
    <>
      {bounds && box(bounds)}
      <div className="rt-float absolute left-3 top-14 z-[5] flex max-w-[calc(100%-5rem)] flex-wrap items-center gap-1 p-1 text-xs">
        <button className="rt-tool" aria-pressed={!pan} onClick={() => setPan(false)}>
          <SquareDashed /> Draw
        </button>
        <button className="rt-tool" aria-pressed={pan} onClick={() => setPan(true)}>
          <Hand /> Pan
        </button>
        <label className="mx-2 flex cursor-pointer items-center gap-1">
          <input
            type="checkbox"
            checked={square}
            onChange={(e) => {
              setSquare(e.target.checked);
              if (bounds && e.target.checked) setBounds(rectangle(bounds[0], bounds[1], true));
            }}
          />{' '}
          Square
        </label>
        <button
          className="rt-tool"
          disabled={!bounds}
          onClick={() => {
            setBounds(null);
            setPan(false);
          }}
        >
          Clear
        </button>
        <button className="rt-tool" onClick={close}>
          Cancel
        </button>
        <button className="rt-primary" disabled={!bounds} onClick={() => setReview(true)}>
          Review area
        </button>
      </div>
      <div className="rt-float pointer-events-none absolute bottom-8 left-3 z-[4] space-y-1 px-4 py-3 text-xs">
        <strong>{bounds ? describe(bounds) : 'Drag across the map to select an area'}</strong>
        <p className="text-muted">
          {bounds ? 'Drag corners to resize or the centre to move. ' : 'Scroll to zoom. '}Up to 60 km per side
          and 2,600 km².
        </p>
      </div>
      {review && bounds && <Review bounds={bounds} back={() => setReview(false)} close={close} />}
    </>
  );
}

export function AreaProgress({ mapRef }: { mapRef: MapRef }) {
  const download = useRoutes((s) => s.download);
  if (!download) return null;
  const { area, running, error, cancelling } = download;
  const done = completed(area);
  const total = area.sections.length;
  const complete = done === total;
  const bytes = [...new Map(area.sections.map((s) => [s.source, s.bytes])).values()].reduce(
    (a, b) => a + b,
    0
  );
  const close = () => useRoutes.setState({ download: null });
  return (
    <div
      className="rt-float absolute bottom-7 right-3 z-[7] w-[20rem] max-w-[85%] space-y-2 p-3 text-xs"
      role="status"
    >
      <div className="flex items-center justify-between gap-2">
        <strong className="truncate">
          {complete ? 'Saved' : running ? 'Downloading' : 'Paused'} · {area.name}
        </strong>
        {!running && (
          <IconButton label="Dismiss download" onClick={close}>
            <X />
          </IconButton>
        )}
      </div>
      <progress className="h-2 w-full accent-accent" value={done} max={total} />
      <p>
        {done}/{total} saved · {total - done} remaining · {error ? 1 : 0} failed · {formatBytes(bytes)}
      </p>
      {error && <p className="rt-error break-words">{error}</p>}
      {!complete && !running && (
        <p className="text-muted">Completed sections are available offline. Resume here or in Saved areas.</p>
      )}
      {running ? (
        <button className="rt-secondary" disabled={cancelling} onClick={pauseArea}>
          {cancelling ? 'Stopping after this section…' : 'Cancel after this section'}
        </button>
      ) : (
        <div className="flex gap-2">
          {!complete && (
            <button className="rt-primary" onClick={() => void downloadArea(area)}>
              {error ? 'Retry' : 'Resume'}
            </button>
          )}
          <button
            className="rt-secondary"
            onClick={() => {
              if (mapRef.current) locate(mapRef.current, area.bounds, true);
              close();
            }}
          >
            Show on map
          </button>
          {complete && (
            <button className="rt-primary" onClick={close}>
              Done
            </button>
          )}
        </div>
      )}
    </div>
  );
}
