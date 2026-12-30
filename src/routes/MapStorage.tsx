import { useEffect, useState } from 'react';
import { Channel, invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { CheckCircle2, FolderOpen, HardDrive, RefreshCw, TriangleAlert } from 'lucide-react';
import { useAppStore } from '@/store/useAppStore';
import { useRoutes, applyStorage, refreshStorage, type StorageInfo } from './store';
import { Modal } from './Controls';
import { formatBytes } from './model';
import './styles.css';

interface Plan {
  current: StorageInfo;
  target: StorageInfo;
  moveError: string | null;
}
interface Progress {
  transferred: number;
  total: number;
  phase: 'copying' | 'verifying' | 'committing';
}
const size = (n: number | null) =>
  n === null ? 'Unknown' : n < 1073741824 ? formatBytes(n) : (n / 1073741824).toFixed(2) + ' GiB';

export function useStorageMonitor(enabled = true) {
  useEffect(() => {
    if (!enabled) return;
    const refresh = () => void refreshStorage();
    refresh();
    window.addEventListener('focus', refresh);
    document.addEventListener('visibilitychange', refresh);
    const timer = window.setInterval(() => {
      const { storage, storageError } = useRoutes.getState();
      // A reconnect needs to be picked up even if the webview was hidden
      // when the disk was mounted. Refresh on foregrounding as well.
      if (storage?.warning || storageError || (storage?.custom && !document.hidden)) refresh();
    }, 8000);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener('focus', refresh);
      document.removeEventListener('visibilitychange', refresh);
    };
  }, [enabled]);
}

function Details({ info }: { info: StorageInfo }) {
  return (
    <div className="space-y-3 rounded-lg border border-border bg-bg p-4">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-medium">
        <span className="flex items-center gap-2 text-muted">
          <HardDrive size={16} />
          {info.custom ? 'Custom folder' : 'Default folder'}
        </span>
        <span className="flex items-center gap-1">
          {info.writable ? (
            <CheckCircle2 className="text-accent" size={15} />
          ) : (
            <TriangleAlert className="text-amber-600" size={15} />
          )}
          {info.writable ? 'Available' : info.available ? 'Read-only' : 'Unavailable'}
        </span>
      </div>
      <p className="select-text break-all text-sm">{info.path}</p>
      <dl className="grid grid-cols-3 gap-2 border-t border-border pt-3 text-xs">
        {[
          ['Saved areas', info.available ? info.regions.length : '—'],
          ['Maps on disk', info.available ? size(info.usedBytes) : '—'],
          ['Free space', size(info.freeBytes)]
        ].map(([label, value]) => (
          <div key={label}>
            <dt className="text-muted">{label}</dt>
            <dd className="mt-1 text-sm font-semibold">{value}</dd>
          </div>
        ))}
      </dl>
      {info.warning && (
        <p
          role="alert"
          className="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs leading-relaxed"
        >
          {info.warning}
        </p>
      )}
    </div>
  );
}

export function MapStorage({ close }: { close?: () => void }) {
  useStorageMonitor(!close);
  // Routing data may have added or removed areas since the map opened.
  useEffect(() => {
    if (close) void refreshStorage();
  }, []);
  const info = useRoutes((s) => s.storage);
  const storageError = useRoutes((s) => s.storageError);
  const downloading = useRoutes((s) => s.download?.running);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const choose = async (reset: boolean) => {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const path = reset
        ? null
        : await open({ directory: true, multiple: false, title: 'Choose Map Storage' });
      if (!reset && !path) return;
      setPlan(await invoke<Plan>('map_storage_preview', { path }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  const change = async (transfer: boolean) => {
    if (!plan || busy) return;
    setBusy(true);
    setCancelling(false);
    setError('');
    const channel = new Channel<Progress>();
    channel.onmessage = (event) => setProgress(event);
    if (transfer) setProgress({ transferred: 0, total: plan.current.usedBytes, phase: 'copying' });
    try {
      const path = plan.target.custom ? plan.target.path : null;
      const result = await invoke<{ storage: StorageInfo; warning: string | null }>('map_storage_change', {
        path,
        previous: plan.current.path,
        transfer,
        progress: channel
      });
      applyStorage(result.storage);
      useAppStore.setState((s) => ({
        settings: s.settings ? { ...s.settings, mapStoragePath: path } : null
      }));
      setNotice(
        result.warning ||
          (transfer
            ? 'Maps verified and moved.'
            : 'Storage location updated. Previous files were left in place.')
      );
      setPlan(null);
    } catch (e) {
      setError(String(e));
      setPlan(null);
      void refreshStorage();
    } finally {
      setBusy(false);
      setProgress(null);
      setCancelling(false);
    }
  };
  const cancel = async () => {
    if (!busy) {
      setPlan(null);
      return;
    }
    setCancelling(true);
    try {
      await invoke('map_storage_cancel');
    } catch (e) {
      setError(String(e));
      setCancelling(false);
    }
  };
  const locked = busy || !!downloading;
  if (plan)
    return (
      <Modal title="Change map storage" locked={busy} onClose={() => setPlan(null)}>
        <div className="space-y-4 overflow-auto p-5 text-sm">
          <Details info={plan.target} />
          {progress ? (
            <div role="status" className="space-y-2">
              <strong>
                {progress.phase === 'committing'
                  ? 'Finishing move…'
                  : cancelling
                    ? 'Cancelling…'
                    : progress.phase === 'copying'
                      ? 'Copying and checking maps…'
                      : 'Verifying map inventory…'}
              </strong>
              <progress
                className="w-full accent-accent"
                max={progress.total || 1}
                value={progress.transferred}
              />
              <p className="text-xs text-muted">
                {size(progress.transferred)} of {size(progress.total)} ·{' '}
                {progress.transferred.toLocaleString()} bytes transferred
              </p>
            </div>
          ) : (
            <>
              <div className="space-y-2">
                <button
                  className="rt-primary w-full"
                  disabled={locked || !!plan.moveError}
                  onClick={() => void change(true)}
                >
                  Move Existing Maps
                </button>
                <p className="text-xs leading-relaxed text-muted">
                  {plan.moveError ||
                    'Copy and verify ' +
                      size(plan.current.usedBytes) +
                      ' from the current folder before removing the originals. Existing destination files stay intact.'}
                </p>
              </div>
              <div className="space-y-2">
                <button
                  className="rt-secondary w-full"
                  disabled={locked || !plan.target.available}
                  onClick={() => void change(false)}
                >
                  Use Selected Folder
                </button>
                <p className="text-xs leading-relaxed text-muted">
                  Load maps already in the selected folder. Leave all previous files in place.
                </p>
              </div>
            </>
          )}
          {error && (
            <p className="rt-error" role="alert">
              {error}
            </p>
          )}
          <button
            className="rt-tool w-full"
            disabled={cancelling || progress?.phase === 'committing' || (busy && !progress)}
            onClick={() => void cancel()}
          >
            Cancel
          </button>
        </div>
      </Modal>
    );
  const content = (
    <div className="space-y-4">
      <p className="text-sm text-muted">
        Choose where to keep offline routing data and the local trail layer. Activities and settings stay on
        this computer.
      </p>
      {info ? (
        <Details info={info} />
      ) : (
        !storageError && (
          <p role="status" className="text-sm">
            Checking storage…
          </p>
        )
      )}
      <div className="flex flex-wrap gap-2">
        <button className="rt-primary" disabled={locked} onClick={() => void choose(false)}>
          <FolderOpen />
          {info?.warning ? 'Choose Another Folder' : 'Choose Folder'}
        </button>
        <button
          className="rt-secondary"
          disabled={busy || !info?.available}
          onClick={() => {
            setError('');
            void invoke('map_storage_open').catch((e) => setError(String(e)));
          }}
        >
          Open Folder
        </button>
        <button className="rt-secondary" disabled={locked || !info?.custom} onClick={() => void choose(true)}>
          Restore Default Location
        </button>
        <button
          className="rt-tool"
          disabled={busy}
          onClick={() => {
            setError('');
            void refreshStorage();
          }}
        >
          <RefreshCw />
          {info?.warning || storageError ? 'Retry' : 'Refresh'}
        </button>
      </div>
      {downloading && (
        <p className="text-xs text-muted">Finish or pause the download before changing folders.</p>
      )}
      {(error || storageError) && (
        <p role="alert" className="rt-error break-words">
          {error || storageError}
        </p>
      )}
      {notice && (
        <p role="status" className="rounded-md bg-accent/10 p-3 text-sm">
          {notice}
        </p>
      )}
      {close && (
        <div className="flex justify-end">
          <button className="rt-secondary" onClick={close}>
            Back to routing data
          </button>
        </div>
      )}
    </div>
  );
  if (close)
    return (
      <Modal title="Map Storage" onClose={close} locked={busy}>
        <div className="overflow-auto p-5">{content}</div>
      </Modal>
    );
  return <section className="rt rounded-xl border border-border bg-panel p-5">{content}</section>;
}
