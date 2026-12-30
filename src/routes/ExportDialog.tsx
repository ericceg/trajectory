import { useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { join } from '@tauri-apps/api/path';
import { open, save } from '@tauri-apps/plugin-dialog';
import { Check, FileCheck2, FolderOpen, LoaderCircle, Plus, ShieldAlert, Trash2 } from 'lucide-react';
import {
  fieldLabels,
  formats,
  labelFor,
  measurements,
  type Kind,
  type Metadata,
  type Preview,
  type Report
} from './model';
import { release } from './store';
import { Modal, IconButton } from './Controls';

const policies = {
  preserve: 'Preserve Existing Metadata',
  edit: 'Edit Existing Metadata',
  fresh: 'Clear All Metadata and Start Fresh'
};
type Policy = keyof typeof policies;

const sports = [
  'running',
  'walking',
  'hiking',
  'cycling',
  'mountaineering',
  'e_biking',
  'swimming',
  'paddling',
  'generic'
];
const subs = [
  'generic',
  'street',
  'trail',
  'track',
  'road',
  'mountain',
  'gravel_cycling',
  'commuting',
  'casual_walking',
  'speed_walking'
];
const groups = ['retained', 'modified', 'generated', 'removed'] as const;
function timeParts(iso = '') {
  return {
    date: iso.slice(0, 10),
    time: iso.slice(11, 19),
    zone: iso.match(/[+-]\d\d:\d\d$/)?.[0] ?? '+00:00'
  };
}

export function MetadataList({ metadata }: { metadata: Metadata }) {
  return Object.keys(metadata).length === 0 ? (
    <p className="text-xs text-muted">No optional metadata</p>
  ) : (
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1.5 text-xs">
      {Object.entries(metadata).map(([k, v]) => (
        <div className="contents" key={k}>
          <dt className="max-w-32 break-words text-muted">{labelFor(k)}</dt>
          <dd className="break-words font-medium">{v}</dd>
        </div>
      ))}
    </dl>
  );
}

function Review({ report }: { report: Report }) {
  return (
    <div className="space-y-4">
      {!!report.warnings.length && (
        <div className="rounded-lg border border-accent/30 bg-accent/5 p-3 text-xs">
          <h4 className="mb-1 flex items-center gap-2 text-sm font-semibold">
            <ShieldAlert size={16} /> Compatibility and privacy
          </h4>
          <ul className="list-disc space-y-1 pl-4">
            {report.warnings.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
      )}
      <div className="grid grid-cols-2 gap-x-6 gap-y-4">
        {groups.map((group) => (
          <section key={group} className="min-w-0">
            <h4 className="mb-2 border-b border-border pb-1 text-sm font-semibold capitalize">{group}</h4>
            <ul className="space-y-1 text-xs">
              {report[group].length ? (
                report[group].map((line, i) => {
                  const [k, ...rest] = line.split(' · ');
                  return (
                    <li className="break-words" key={i}>
                      {[labelFor(k), ...rest].join(' · ')}
                    </li>
                  );
                })
              ) : (
                <li className="text-muted">None</li>
              )}
            </ul>
          </section>
        ))}
      </div>
    </div>
  );
}

export function ExportDialog({
  doc,
  maker,
  onClose
}: {
  doc: Preview;
  maker: boolean;
  onClose: (path?: string) => void;
}) {
  const [kind, setKind] = useState<Kind>(maker || doc.kind === 'draft' ? 'track' : doc.kind);
  const [policy, setPolicy] = useState<Policy>(doc.kind === 'draft' ? 'edit' : 'preserve');
  const [metadata, setMeta] = useState<Metadata>(doc.metadata);
  const [tags, setTags] = useState<[string, string][]>([]);
  const [clock, setClock] = useState(timeParts(doc.metadata.dateTime));
  const initialName = doc.filename ? doc.filename.replace(/\.[^.]+$/, '') + '-copy' : 'route';
  const [filename, setFilename] = useState(initialName);
  const [directory, setDirectory] = useState('');
  const [keep, setKeep] = useState(Object.keys(measurements));
  const [prepared, setPrepared] = useState<[number, Report]>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const scroll = useRef<HTMLDivElement>(null);
  const fit = kind === 'course' || kind === 'activity';
  const extension = fit ? 'fit' : 'gpx';
  const output = filename.trim().replace(/\.(gpx|fit)$/i, '') + '.' + extension;
  const update = (k: string, v: string) => setMeta({ ...metadata, [k]: v });
  const choose = (value: Policy) => {
    if (policy === value) return;
    setPolicy(value);
    const data = value === 'fresh' ? {} : doc.metadata;
    setMeta(Object.fromEntries(Object.entries(data).filter(([k]) => !k.startsWith('tag.'))));
    setTags(
      Object.entries(data)
        .filter(([k]) => k.startsWith('tag.'))
        .map(([k, v]) => [k.slice(4), v])
    );
    setClock(timeParts(data.dateTime));
    if (value === 'fresh') setFilename('');
    else if (!filename) setFilename(initialName);
    setKeep(Object.keys(measurements).filter((k) => value !== 'fresh' || k !== 'time'));
    setError('');
  };
  const changeTime = (key: keyof typeof clock, value: string) => {
    const next = { ...clock, [key]: value };
    setClock(next);
    const time = next.time || '00:00:00';
    update(
      'dateTime',
      next.date ? next.date + 'T' + time + (time.length === 5 ? ':00' : '') + next.zone : ''
    );
  };
  const field = (key: string) => (
    <label className="rt-label" key={key}>
      {labelFor(key)}
      <input
        className="rt-input"
        value={metadata[key] ?? ''}
        onChange={(e) => update(key, e.target.value)}
        list={key === 'sport' || key === 'subSport' ? key : undefined}
        maxLength={key === 'description' ? 4096 : 250}
      />
    </label>
  );
  const discard = () => {
    if (prepared) release([prepared[0]]);
    setPrepared(undefined);
    setError('');
  };
  const folder = async () => {
    try {
      const chosen = await open({ directory: true, multiple: false, title: 'Choose destination folder' });
      if (chosen) setDirectory(chosen);
    } catch (e) {
      setError(String(e));
    }
  };
  const next = async () => {
    setBusy(true);
    setError('');
    try {
      if (prepared) {
        const chosen = await save({
          title: 'Save ' + formats[kind],
          filters: [{ name: formats[kind], extensions: [extension] }],
          defaultPath: directory ? await join(directory, output) : output
        });
        if (!chosen) return;
        const path = chosen.toLowerCase().endsWith('.' + extension) ? chosen : chosen + '.' + extension;
        await invoke('route_save', { token: prepared[0], path });
        onClose(path);
      } else {
        if (!filename.trim() || output === '.' + extension || /[\\/:*?"<>|]/.test(filename))
          throw Error('Enter a valid filename without a folder path.');
        if (policy !== 'preserve' && !clock.date && clock.time)
          throw Error('Choose a date for the start time.');
        const fields = { ...metadata };
        for (const [key, value] of tags) {
          const k = 'tag.' + key.trim();
          if (!key.trim() || !value.trim() || Object.hasOwnProperty.call(fields, k))
            throw Error('Give every tag a unique key and a value.');
          fields[k] = value;
        }
        const preview = await invoke<[number, Report]>('route_prepare', {
          id: doc.id,
          options: { kind, policy, metadata: fields, keep },
          maker
        });
        setPrepared(preview);
        if (scroll.current) scroll.current.scrollTop = 0;
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      wide
      title={prepared ? 'Review export' : maker ? 'Export route' : 'Convert file'}
      locked={busy}
      onClose={() => {
        discard();
        onClose();
      }}
    >
      <div className="min-h-0 space-y-4 overflow-y-auto px-5 py-4" ref={scroll}>
        {prepared ? (
          <>
            <div className="flex items-center gap-2 break-all text-sm font-semibold">
              <FileCheck2 size={18} /> {output} · {formats[kind]}
            </div>
            <Review report={prepared[1]} />
          </>
        ) : (
          <fieldset disabled={busy} className="min-w-0 space-y-4">
            <div className="grid grid-cols-[1fr_1.35fr_1fr] items-end gap-3">
              <label className="rt-label">
                Output format
                <select className="rt-input" value={kind} onChange={(e) => setKind(e.target.value as Kind)}>
                  {Object.entries(formats)
                    .filter(([v]) => v !== 'activity' || (!maker && doc.kind === 'activity'))
                    .map(([v, label]) => (
                      <option value={v} key={v}>
                        {label}
                      </option>
                    ))}
                </select>
              </label>
              <label className="rt-label">
                Filename
                <span className="flex items-center gap-1">
                  <input
                    className="rt-input min-w-0"
                    placeholder="Filename"
                    value={filename}
                    maxLength={180}
                    onChange={(e) => setFilename(e.target.value)}
                  />
                  .{extension}
                </span>
              </label>
              <button
                className="rt-secondary !py-2"
                title={directory || 'Optional. Choose a folder in the save dialog.'}
                onClick={() => void folder()}
              >
                <FolderOpen />
                <span className="truncate">{directory || 'Destination folder'}</span>
              </button>
            </div>
            <div className="space-y-3 border-y border-border py-4">
              <div
                className="flex flex-wrap gap-1 rounded-lg bg-bg p-1"
                role="group"
                aria-label="Metadata policy"
              >
                {Object.entries(policies).map(([value, label]) => (
                  <button
                    key={value}
                    aria-pressed={policy === value}
                    className="rt-tool flex-1 whitespace-nowrap"
                    onClick={() => choose(value as Policy)}
                  >
                    {label}
                  </button>
                ))}
              </div>
              {policy === 'preserve' ? (
                <MetadataList metadata={doc.metadata} />
              ) : (
                <>
                  <p className="text-xs text-muted">
                    {policy === 'fresh'
                      ? 'Original metadata, hidden extensions and original timestamps will be removed. '
                      : ''}
                    The internal name appears on the device. The filename is separate.
                  </p>
                  <div className="grid grid-cols-3 gap-3">
                    {['name', 'activityName', 'author', 'creator', 'sport', 'subSport'].map(field)}
                    <datalist id="sport">
                      {sports.map((s) => (
                        <option key={s} value={s} />
                      ))}
                    </datalist>
                    <datalist id="subSport">
                      {subs.map((s) => (
                        <option key={s} value={s} />
                      ))}
                    </datalist>
                    <label className="rt-label">
                      Date
                      <input
                        className="rt-input"
                        type="date"
                        value={clock.date}
                        onChange={(e) => changeTime('date', e.target.value)}
                      />
                    </label>
                    <label className="rt-label">
                      Start time
                      <input
                        className="rt-input"
                        type="time"
                        step="1"
                        value={clock.time}
                        onChange={(e) => changeTime('time', e.target.value)}
                      />
                    </label>
                    <label className="rt-label">
                      Time zone (UTC offset)
                      <input
                        className="rt-input"
                        value={clock.zone}
                        placeholder="+00:00"
                        onChange={(e) => changeTime('zone', e.target.value)}
                      />
                    </label>
                    {['description', 'keywords', 'device'].map(field)}
                  </div>
                  <details>
                    <summary className="cursor-pointer text-xs font-semibold">
                      Advanced fields and custom tags
                    </summary>
                    <div className="mt-3 grid grid-cols-3 gap-3">
                      {[
                        'manufacturer',
                        'product',
                        'serial',
                        'comment',
                        'source',
                        ...Object.keys(metadata).filter((k) => !fieldLabels[k] && !k.startsWith('tag.'))
                      ].map(field)}
                    </div>
                    {tags.map(([k, v], i) => (
                      <div key={i} className="mt-2 flex items-center gap-2">
                        <input
                          className="rt-input"
                          aria-label="Tag key"
                          placeholder="Key"
                          value={k}
                          onChange={(e) =>
                            setTags(tags.map((pair, j) => (j === i ? [e.target.value, v] : pair)))
                          }
                        />
                        <input
                          className="rt-input"
                          aria-label="Tag value"
                          placeholder="Value"
                          value={v}
                          onChange={(e) =>
                            setTags(tags.map((pair, j) => (j === i ? [k, e.target.value] : pair)))
                          }
                        />
                        <IconButton
                          label="Remove tag"
                          onClick={() => setTags(tags.filter((_, j) => j !== i))}
                        >
                          <Trash2 />
                        </IconButton>
                      </div>
                    ))}
                    <button className="rt-secondary mt-2" onClick={() => setTags([...tags, ['', '']])}>
                      <Plus /> Add tag
                    </button>
                  </details>
                </>
              )}
            </div>
            <fieldset className="grid grid-cols-4 gap-2">
              <legend className="mb-2 text-sm font-semibold">Include in output</legend>
              {Object.entries(measurements).map(([key, label]) => {
                const available =
                  key === 'time'
                    ? doc.stats.timeCount > 0 && policy !== 'fresh'
                    : key === 'elevation'
                      ? !!doc.stats.elevationCount
                      : doc.stats.sensors.includes(key) ||
                        (key === 'other' && doc.stats.sensors.some((k) => !measurements[k])) ||
                        doc.kind === 'activity';
                return (
                  <label
                    className={
                      'flex items-center gap-1.5 text-xs ' + (available ? '' : 'text-muted opacity-60')
                    }
                    key={key}
                  >
                    <input
                      type="checkbox"
                      disabled={!available}
                      checked={available && keep.includes(key)}
                      onChange={(e) =>
                        setKeep(e.target.checked ? [...keep, key] : keep.filter((k) => k !== key))
                      }
                    />
                    {label}
                  </label>
                );
              })}
            </fieldset>
            <p className="text-xs leading-relaxed text-muted">
              {fit
                ? 'FIT requires an identity and a timeline. Missing IDs and times are generated for structure. Extended tags use a Trajectory memo.'
                : 'GPX 1.1 requires a creator. Blank creators become Trajectory. Tracks preserve segment boundaries.'}
            </p>
          </fieldset>
        )}
        <p className="flex items-center gap-2 text-xs text-muted">
          <ShieldAlert size={16} /> GPS coordinates can reveal sensitive locations even after metadata is
          removed.
        </p>
      </div>
      <footer className="flex items-center justify-end gap-3 border-t border-border px-5 py-3">
        {error && (
          <p className="rt-error mr-auto max-h-20 overflow-auto break-words" role="alert">
            {error}
          </p>
        )}
        {!error && (
          <p className="mr-auto text-xs text-muted">
            The save dialog creates a new file. Existing files are protected.
          </p>
        )}
        {prepared && (
          <button disabled={busy} className="rt-secondary" onClick={discard}>
            Back
          </button>
        )}
        <button className="rt-primary shrink-0" disabled={busy} onClick={() => void next()}>
          {busy ? <LoaderCircle className="animate-spin" /> : prepared ? <Check /> : <FileCheck2 />}
          {prepared ? 'Save as…' : 'Review export'}
        </button>
      </footer>
    </Modal>
  );
}
