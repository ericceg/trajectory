import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { Decoder, Encoder, Profile, Stream } from '@garmin/fitsdk';
import { createServer } from 'vite';
import { mockIPC, clearMocks } from '@tauri-apps/api/mocks';

// A synthetic recording with a dummy device ID for metadata filtering.
function recording() {
  const e = new Encoder();
  const msg = (key, body) => e.onMesg(Profile.MesgNum[key], body);
  const startTime = new Date('2024-03-10T09:00:00Z');
  const timestamp = new Date(+startTime + 60000);
  msg('FILE_ID', {
    type: 'activity',
    manufacturer: 'garmin',
    product: 1,
    serialNumber: 7654321,
    timeCreated: startTime
  });
  msg('DEVICE_INFO', {
    timestamp: startTime,
    deviceIndex: 0,
    productName: 'Personal watch',
    serialNumber: 7654321
  });
  msg('EVENT', { timestamp: startTime, event: 'timer', eventType: 'start' });
  for (let i = 0; i < 3; i++) {
    msg('RECORD', {
      timestamp: new Date(+startTime + 30000 * i),
      positionLat: 457000000 + 11000 * i,
      positionLong: -1450000000 + 1300 * i,
      heartRate: 130 + i,
      cadence: 70,
      altitude: 10 + i,
      speed: 3,
      distance: 90 * i,
      power: 160,
      temperature: 12
    });
  }
  msg('EVENT', { timestamp, event: 'timer', eventType: 'stopAll' });
  const summary = {
    timestamp,
    startTime,
    totalElapsedTime: 60,
    totalTimerTime: 60,
    totalDistance: 180,
    avgHeartRate: 131,
    sport: 'running',
    subSport: 'trail',
    totalCalories: 20
  };
  msg('LAP', { ...summary, messageIndex: 0 });
  msg('SESSION', { ...summary, firstLapIndex: 0, numLaps: 1, sportProfileName: 'Private run' });
  msg('ACTIVITY', {
    timestamp,
    totalTimerTime: 60,
    numSessions: 1,
    localTimestamp: timestamp.valueOf() / 1000 - 631065600,
    type: 'manual'
  });
  return e.close();
}

function decode(bytes) {
  const decoder = new Decoder(Stream.fromByteArray(bytes));
  assert.equal(decoder.isFIT(), true);
  assert.equal(decoder.checkIntegrity(), true);
  const { messages, errors } = decoder.read();
  assert.deepEqual(errors, []);
  return messages;
}

test('Garmin SDK validates Course CRCs, Activity rewrites, sensor privacy and timestamps', () => {
  const dir = mkdtempSync(join(tmpdir(), 'trajectory-sdk-'));
  try {
    const raw = recording();
    writeFileSync(join(dir, 'activity.fit'), raw);
    execFileSync(
      'cargo',
      [
        'test',
        '--locked',
        '--manifest-path',
        'src-tauri/Cargo.toml',
        'routes::tests::sdk_interop',
        '--',
        '--ignored',
        '--exact'
      ],
      {
        env: { ...process.env, TRAJECTORY_SDK_DIR: dir },
        stdio: 'inherit'
      }
    );
    const course = decode(readFileSync(join(dir, 'course.fit')));
    assert.equal(course.fileIdMesgs[0].type, 'course');
    assert.equal(course.courseMesgs[0].name, 'Private & track');
    assert.equal(course.courseMesgs[0].sport, 'running');
    assert.equal(course.sessionMesgs, undefined);
    assert.deepEqual(
      course.eventMesgs.map((e) => e.eventType),
      ['start', 'stopDisableAll']
    );
    const points = course.recordMesgs;
    assert.equal(points.length, 7);
    assert.equal(points[0].positionLat, Math.round((37 * 2 ** 31) / 180));
    assert.equal(points[0].heartRate, 137);
    assert.equal(points[0].temperature, -6);
    assert.equal(points[4].altitude, undefined);
    assert.equal(points[3].distance, points[2].distance);
    assert.equal(points.at(-1).distance, course.lapMesgs[0].totalDistance);
    assert(Math.abs(points.at(-1).distance - 395) < 3);
    assert(
      points.every((p, i) => p.timestamp instanceof Date && (!i || p.timestamp >= points[i - 1].timestamp))
    );

    const edited = decode(readFileSync(join(dir, 'edited.fit')));
    assert.deepEqual(edited.recordMesgs, decode(raw).recordMesgs);
    assert.equal(edited.sessionMesgs[0].sportProfileName, 'Waterfront');
    assert.equal(edited.fileIdMesgs[0].serialNumber, 7654321);
    const bytes = readFileSync(join(dir, 'clean.fit'));
    const clean = decode(bytes);
    assert.equal(clean.fileIdMesgs[0].type, 'activity');
    assert.notEqual(clean.fileIdMesgs[0].serialNumber, 7654321);
    assert.equal(clean.deviceInfoMesgs, undefined);
    assert(!bytes.includes('Private run') && !bytes.includes('Personal watch'));
    assert.equal(clean.sessionMesgs[0].sportProfileName, 'Waterfront');
    assert.equal(clean.sessionMesgs[0].avgHeartRate, undefined);
    assert.equal(clean.lapMesgs[0].avgHeartRate, undefined);
    assert.equal(clean.sessionMesgs[0].totalTimerTime, 60);
    assert.equal(clean.sessionMesgs[0].totalCalories, 20);
    assert.equal(clean.recordMesgs[0].timestamp.toISOString(), '2000-01-01T00:00:00.000Z');
    assert.equal(clean.recordMesgs.length, 3);
    for (const point of clean.recordMesgs) {
      assert.equal(point.heartRate, undefined);
      assert.equal(point.temperature, undefined);
      assert.equal(point.cadence, 70);
      assert.equal(point.power, 160);
    }
    assert.match(readFileSync(join(dir, 'track.gpx'), 'utf8'), /<gpxtpx:hr>130<\/gpxtpx:hr>/);
  } finally {
    rmSync(dir, { force: true, recursive: true });
  }
});

test('history, cancellation, stale results and independent converter state', async () => {
  const server = await createServer({
    appType: 'custom',
    server: { middlewareMode: true, hmr: false, ws: false },
    optimizeDeps: { noDiscovery: true, entries: [] }
  });
  globalThis.window = {};
  const pending = [];
  const released = [];
  mockIPC((cmd, args) => {
    if (cmd === 'route_release') {
      released.push(...args.ids);
      return;
    }
    return new Promise((resolve) => pending.push((id) => resolve({ id, stats: { count: 2 } })));
  });
  try {
    const { useRoutes } = await server.ssrLoadModule('/src/routes/store.ts');
    const get = useRoutes.getState;
    const add = { action: 'add', xy: [1, 2], mode: 'straight', profile: 'foot' };
    const old = get().change(add);
    const next = get().change(add);
    pending[1](2);
    await next;
    pending[0](1);
    await old;
    assert.equal(get().maker.id, 2);
    assert(released.includes(1));
    const canceled = get().change(add);
    get().cancel();
    pending[2](3);
    await canceled;
    assert.equal(get().maker.id, 2);
    get().clear();
    assert.equal(get().maker, null);
    get().undo();
    assert.equal(get().maker.id, 2);
    get().redo();
    assert.equal(get().maker, null);
    const loading = get().load('route.gpx');
    pending[3](4);
    await loading;
    get().openMaker();
    get().unload();
    assert.equal(get().maker.id, 4);
    assert(!released.includes(4));
    get().undo();
    get().undo();
    assert.equal(get().maker.id, 2);
  } finally {
    clearMocks();
    delete globalThis.window;
    await server.close();
  }
});

test('a new region retries the failed start once, without reviving dismissed or stale edits', async () => {
  const server = await createServer({
    appType: 'custom',
    server: { middlewareMode: true, hmr: false, ws: false },
    optimizeDeps: { noDiscovery: true, entries: [] }
  });
  globalThis.window = {};
  const pending = [];
  const attempts = [];
  mockIPC((cmd, args) => {
    if (cmd === 'route_regions') return new Promise((resolve) => pending.push(resolve));
    if (cmd === 'route_edit') {
      attempts.push(args);
      if (attempts.length !== 2) throw new Error('Routing failed. Start has no routing data.');
      return { id: 42, stats: { count: 1 } };
    }
  });
  try {
    const { useRoutes, updateRegions } = await server.ssrLoadModule('/src/routes/store.ts');
    const get = useRoutes.getState;
    const list = updateRegions({ action: 'list' });
    const edit = { action: 'add', xy: [1, 2], mode: 'follow', profile: 'foot' };
    await get().change(edit);
    assert.equal(get().maker, null);
    assert.equal(get().failed, edit);
    const added = updateRegions({ action: 'download' });
    pending[1]([{ id: '2' }]);
    await added;
    pending[0]([]);
    await list;
    assert.equal(get().regions[0].id, '2');
    assert.equal(get().maker.id, 42);
    assert.equal(get().error, '');
    assert.deepEqual(attempts[1], { id: null, edit, manual: false, hikeLimit: 3 });
    await get().change({ ...edit, xy: [3, 4] });
    const other = updateRegions({ action: 'import' });
    get().cancel();
    pending[2]([{ id: '3' }, { id: '2' }]);
    await other;
    assert.equal(attempts.length, 3);
    assert.equal(get().maker.id, 42);
  } finally {
    clearMocks();
    delete globalThis.window;
    await server.close();
  }
});

test('existing preferences survive first use and only the Route Tools tab persists', async () => {
  const server = await createServer({
    appType: 'custom',
    server: { middlewareMode: true, hmr: false, ws: false },
    optimizeDeps: { noDiscovery: true, entries: [] }
  });
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  const old = {
    settingsActiveTab: 'athlete',
    heatmapReducedMapComplexity: true,
    heatmapViewMode: 'time',
    activitiesCategory: 'Running',
    lastSectionRoutes: { dashboard: '/', activities: '/activities', heatmap: '/heatmap',
      analytics: '/analytics', settings: '/settings' }
  };
  const key = 'trajectory-ui-state';
  const data = new Map([[key, JSON.stringify({ version: 0, state: old })]]);
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: { getItem: k => data.get(k) ?? null, setItem: (k, v) => data.set(k, v) }
  });
  try {
    const { useUiStateStore: ui } = await server.ssrLoadModule('/src/store/useUiStateStore.ts');
    assert.equal(ui.getState().routeTab, 'maker');
    ui.getState().setLastSectionRoute('routeTools', '/route-tools');
    ui.getState().setRouteTab('converter');
    const saved = JSON.parse(data.get(key)).state;
    assert.deepEqual(saved.lastSectionRoutes, { ...old.lastSectionRoutes, routeTools: '/route-tools' });
    assert.equal(saved.routeTab, 'converter');
    for (const field of Object.keys(old).filter(k => k !== 'lastSectionRoutes')) {
      assert.equal(saved[field], old[field]);
    }
    for (const field of ['maker', 'converter', 'past', 'future', 'regions', 'makerView']) {
      assert.ok(!(field in saved));
    }
    ui.setState({ routeTab: 'maker' });
    data.set(key, JSON.stringify({ version: 0, state: saved }));
    await ui.persist.rehydrate();
    assert.equal(ui.getState().routeTab, 'converter');
  } finally {
    if (previous) Object.defineProperty(globalThis, 'localStorage', previous);
    else delete globalThis.localStorage;
    await server.close();
  }
});

test('area geometry, partial coverage and unique storage accounting', async () => {
  const server = await createServer({
    appType: 'custom', server: { middlewareMode: true, hmr: false, ws: false },
    optimizeDeps: { noDiscovery: true, entries: [] }
  });
  try {
    const { dimensions, rectangle, recoveredBytes, coverageBounds } = await server.ssrLoadModule('/src/routes/model.ts');
    for (const a of [[6, 45], [12, -32], [-113, 70]]) {
      const b = [a[0] - 0.2, a[1] - 0.15];
      const { width, height, area } = dimensions(rectangle(a, b, true));
      assert(Math.abs(width - height) < 1e-8 && Math.abs(area - width ** 2) < 1e-6);
      assert.deepEqual(rectangle(a, b, false), [b, a]);
    }
    const one = [[0, 0], [1, 1]];
    const two = [[1, 0], [2, 1]];
    const bounds = [[0, 0], [2, 1]];
    const a = { id: '1', descriptorBytes: 10, bounds, grouped: true, sections: [
      { source: '11', bytes: 150, bounds: one }, { source: '11', bytes: 150, bounds: two }
    ] };
    const b = { id: '2', descriptorBytes: 20, bounds, grouped: true, sections: [
      { source: '11', bytes: 150, bounds: one }, { source: null, bytes: 0, bounds: two }
    ] };
    assert.deepEqual(coverageBounds(a), [bounds]);
    assert.deepEqual(coverageBounds(b), [one]);
    assert.equal(recoveredBytes([a, b], new Set(['1'])), 10);
    assert.equal(recoveredBytes([a, b], new Set(['1', '2'])), 180);
    assert.equal(recoveredBytes([a, b], new Set()), 0);
  } finally { await server.close(); }
});

test('cancel at a section boundary, resume after failure, preserve history on batch removal and pass grade on edits', async () => {
  const server = await createServer({
    appType: 'custom', server: { middlewareMode: true, hmr: false, ws: false },
    optimizeDeps: { noDiscovery: true, entries: [] }
  });
  globalThis.window = {};
  let stored = '99';
  globalThis.window.localStorage = { getItem: () => stored, setItem: (_, v) => { stored = v; } };
  const pending = [];
  const attempts = [];
  const saved = (done) => ({ id: '11', sections: [0, 1, 2].map((i) => ({source: i < done ? 'k' + i : null})) });
  mockIPC((cmd, args) => {
    if (cmd === 'route_area') {
      assert.equal(args.request.action, 'step');
      return new Promise((ok, fail) => pending.push({ ok, fail }));
    }
    if (cmd === 'route_remove_regions') {
      assert.deepEqual(args.ids, ['11', '12']);
      return { regions: [{ id: '12' }], failed: ['Failed area 12'] };
    }
    if (cmd === 'route_edit') {
      attempts.push(args);
      return { id: 81, stats: { count: 2 } };
    }
  });
  try {
    const { useRoutes, downloadArea, pauseArea, removeRegions, saveGrade } = await server.ssrLoadModule('/src/routes/store.ts');
    const get = useRoutes.getState;
    assert.equal(get().hikeLimit, 3);
    saveGrade(5);
    saveGrade(8);
    assert.equal(stored, '5');
    await get().change({action: 'reverse'});
    assert.equal(attempts[0].hikeLimit, 5);
    const {maker, past} = get();
    const download = downloadArea(saved(0));
    pauseArea();
    pending[0].ok(saved(1));
    await download;
    assert.equal(pending.length, 1);
    assert.equal(get().download.running, false);
    assert.deepEqual(get().regions[0], saved(1));
    const resume = downloadArea(get().regions[0]);
    pending[1].fail('Rate limit');
    await resume;
    assert.equal(get().download.error, 'Rate limit');
    assert.deepEqual(get().download.area, saved(1));
    const retry = downloadArea(get().regions[0]);
    pending[2].ok(saved(2));
    await new Promise((resolve) => setImmediate(resolve));
    pending[3].ok(saved(3));
    await retry;
    assert.equal(get().download.error, '');
    assert.deepEqual(get().regions, [saved(3)]);
    assert.deepEqual(await removeRegions(['11','12']), ['Failed area 12']);
    assert.equal(get().download, null);
    assert.deepEqual(get().regions, [{id:'12'}]);
    assert.equal(get().maker, maker);
    assert.equal(get().past, past);
  } finally {
    clearMocks();
    delete globalThis.window;
    await server.close();
  }
});

test('a late storage poll cannot restore old coverage after switching folders', async () => {
  const server = await createServer({
    appType: 'custom', server: { middlewareMode: true, hmr: false, ws: false },
    optimizeDeps: { noDiscovery: true, entries: [] }
  });
  globalThis.window = {};
  let finish;
  mockIPC((cmd) => {
    assert.equal(cmd, 'map_storage_status');
    return new Promise((resolve) => { finish = resolve; });
  });
  try {
    const {useRoutes, applyStorage, refreshStorage} = await server.ssrLoadModule('/src/routes/store.ts');
    const old = refreshStorage();
    const saved = {path:'new', regions:[{id:'2'}], available:true, writable:true};
    useRoutes.setState({download:{area:{id:'1'},running:false}});
    applyStorage(saved);
    finish({path:'old',regions:[{id:'1'}]});
    await old;
    assert.deepEqual(useRoutes.getState().regions, saved.regions);
    assert.equal(useRoutes.getState().storage.path, 'new');
    assert.equal(useRoutes.getState().download, null);
  } finally {
    clearMocks();
    delete globalThis.window;
    await server.close();
  }
});
