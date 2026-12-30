import { useState } from 'react';
import { Check, X } from 'lucide-react';
import { useUiStateStore } from '@/store/useUiStateStore';
import { Converter } from '@/routes/Converter';
import { ExportDialog } from '@/routes/ExportDialog';
import { RouteMap } from '@/routes/RouteMap';
import { useRoutes } from '@/routes/store';
import type { Preview } from '@/routes/model';
import '@/routes/styles.css';

export default function RouteToolsPage() {
  const tab = useUiStateStore((s) => s.routeTab);
  const setTab = useUiStateStore((s) => s.setRouteTab);
  const maker = tab === 'maker';
  const [document, setDocument] = useState<Preview | null>(null);
  const [saved, setSaved] = useState('');
  const configure = () => {
    setSaved('');
    setDocument(useRoutes.getState()[tab]);
  };
  return (
    <div className="rt flex h-[calc(100vh-3rem)] min-h-[580px] flex-col gap-4">
      <header className="flex shrink-0 items-center justify-between">
        <h2 className="text-3xl font-semibold">Route Tools</h2>
        <div
          className="inline-flex rounded-lg border border-border bg-panel p-1"
          role="tablist"
          aria-label="Route Tools"
        >
          {(['maker', 'converter'] as const).map((key) => (
            <button
              role="tab"
              key={key}
              aria-selected={tab === key}
              onClick={() => {
                setTab(key);
                setSaved('');
              }}
              className={
                'rounded-md px-4 py-1.5 text-sm font-medium transition-colors ' +
                (tab === key ? 'bg-accent text-white' : 'text-muted hover:bg-bg hover:text-foreground')
              }
            >
              {key === 'maker' ? 'Route Maker' : 'File Converter'}
            </button>
          ))}
        </div>
      </header>
      <div role="tabpanel" className="min-h-0 flex-1">
        {maker ? <RouteMap maker onExport={configure} /> : <Converter onExport={configure} />}
      </div>
      {document && (
        <ExportDialog
          doc={document}
          maker={maker}
          onClose={(path) => {
            setDocument(null);
            setSaved(path || '');
          }}
        />
      )}
      {saved && (
        <div
          role="status"
          className="rt-float fixed bottom-8 right-8 z-[70] flex max-w-lg items-center gap-2 p-3 text-xs"
        >
          <Check className="shrink-0 text-accent" size={18} />
          <span className="break-all">Saved {saved}</span>
          <button aria-label="Dismiss" onClick={() => setSaved('')}>
            <X size={16} />
          </button>
        </div>
      )}
    </div>
  );
}
