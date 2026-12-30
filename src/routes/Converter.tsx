import { useEffect, useState } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { open } from '@tauri-apps/plugin-dialog';
import { ArrowRightLeft, FileUp, FolderOpen, LoaderCircle, LockKeyhole, Route, X } from 'lucide-react';
import { useUiStateStore } from '@/store/useUiStateStore';
import { formats, labelFor } from './model';
import { useRoutes } from './store';
import { IconButton } from './Controls';
import { MetadataList } from './ExportDialog';
import { RouteMap } from './RouteMap';

export function Converter({ onExport }: { onExport: () => void }) {
  const { converter: doc, load, unload, importing, importError, openMaker } = useRoutes();
  const [drag, setDrag] = useState(false);
  const setTab = useUiStateStore((s) => s.setRouteTab);
  useEffect(() => {
    let alive = true;
    const unlisten = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (!alive || document.querySelector('[aria-modal="true"]')) return;
      setDrag(payload.type === 'enter' || payload.type === 'over');
      if (payload.type === 'drop') {
        if (payload.paths.length === 1) void load(payload.paths[0]);
        else useRoutes.setState({ importError: 'Drop one file at a time.' });
      }
    });
    return () => {
      alive = false;
      void unlisten.then((off) => off());
    };
  }, [load]);

  const browse = async () => {
    try {
      const path = await open({
        directory: false,
        multiple: false,
        filters: [{ name: 'GPX and FIT files', extensions: ['gpx', 'fit'] }]
      });
      if (path) await load(path);
    } catch (e) {
      useRoutes.setState({ importError: String(e) });
    }
  };
  const picker = (
    <button
      className={doc ? 'rt-secondary' : 'rt-primary'}
      disabled={importing}
      onClick={() => void browse()}
    >
      <FolderOpen /> Browse Files
    </button>
  );
  const error = importError && (
    <p role="alert" className="rt-error break-words">
      {importError}
    </p>
  );
  const loading = (
    <div className="rt-status">
      <LoaderCircle className="animate-spin" /> Reading GPS data…
    </div>
  );
  const duration = doc?.stats.duration;
  return (
    <section className={'relative h-full min-h-0 rounded-xl ' + (drag ? 'ring-2 ring-accent' : '')}>
      {drag && (
        <div className="absolute inset-0 z-[60] grid place-items-center rounded-xl bg-panel/90 text-lg font-semibold text-accent">
          Drop GPX or FIT file
        </div>
      )}
      {doc && doc.kind !== 'draft' ? (
        <div className="grid h-full grid-cols-[minmax(0,1fr)_17rem] gap-4">
          <RouteMap maker={false} onExport={onExport} />
          <section className="flex min-h-0 flex-col overflow-hidden rounded-xl border border-border bg-panel">
            <div className="flex items-center gap-1 border-b border-border px-4 py-3">
              <div className="min-w-0 flex-1">
                <div className="mb-1 text-xs font-medium text-muted">{formats[doc.kind]}</div>
                <h3 className="break-all text-sm font-semibold">{doc.filename}</h3>
              </div>
              <IconButton label="Close file" onClick={unload}>
                <X />
              </IconButton>
            </div>
            <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
              {importing && loading}
              {error}
              <div className="grid grid-cols-2 gap-3 text-xs">
                {[
                  ['Coordinates', doc.stats.count.toLocaleString()],
                  ['Segments', doc.parts.length],
                  ['Distance', (doc.stats.distance / 1000).toFixed(2) + ' km'],
                  [
                    'Duration',
                    duration == null
                      ? 'Unavailable'
                      : [
                          Math.floor(duration / 3600),
                          Math.floor(duration / 60) % 60,
                          Math.floor(duration % 60)
                        ]
                          .map((v) => String(v).padStart(2, '0'))
                          .join(':')
                  ]
                ].map(([name, value]) => (
                  <div key={name}>
                    <div className="text-muted">{name}</div>
                    <strong className="text-sm">{value}</strong>
                  </div>
                ))}
              </div>
              <div>
                <h4 className="mb-1 text-xs font-semibold">Sensors</h4>
                <p className="break-words text-xs text-muted">
                  {doc.stats.sensors.map(labelFor).join(', ') || 'No GPS-linked sensor data'}
                </p>
              </div>
              <div>
                <h4 className="mb-2 text-sm font-semibold">Metadata</h4>
                <MetadataList metadata={doc.metadata} />
              </div>
              {doc.parts.some((p) => p.title && p.title !== doc.metadata.name) && (
                <div className="text-xs text-muted">
                  Track names · {[...new Set(doc.parts.map((p) => p.title).filter(Boolean))].join(', ')}
                </div>
              )}
              {!!doc.extras.length && (
                <details className="text-xs text-muted">
                  <summary className="cursor-pointer">Additional source fields</summary>
                  <p className="mt-1 break-words">{doc.extras.join(', ')}</p>
                </details>
              )}
            </div>
            <div className="grid gap-2 border-t border-border p-4">
              <button className="rt-primary" disabled={importing} onClick={onExport}>
                <ArrowRightLeft /> Convert / edit metadata
              </button>
              <button
                className="rt-secondary"
                disabled={importing}
                onClick={() => {
                  openMaker();
                  setTab('maker');
                }}
              >
                <Route /> Open in Route Maker
              </button>
              {picker}
            </div>
          </section>
        </div>
      ) : (
        <div className="flex h-full flex-col items-center justify-center rounded-xl border-2 border-dashed border-border bg-panel px-8">
          <div className="mb-5 grid h-16 w-16 place-items-center rounded-2xl bg-accent/10 text-accent">
            <FileUp size={32} strokeWidth={1.6} />
          </div>
          <h3 className="text-xl font-semibold">Drop a GPX or FIT file here</h3>
          <p className="mb-5 mt-2 text-sm text-muted">Convert tracks, routes, courses and GPS activities.</p>
          {importing ? loading : picker}
          <p className="mb-4 mt-5 flex items-center gap-1.5 text-xs text-muted">
            <LockKeyhole size={14} /> Files stay on this device
          </p>
          {error}
        </div>
      )}
    </section>
  );
}
