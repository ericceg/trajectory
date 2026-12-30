import maplibregl, { type Map as MapLibre } from 'maplibre-gl';
import type { FeatureCollection, Feature, Point, LineString } from 'geojson';
import type { Coord, Preview, Selection } from './model';
import { coverageBounds, endpoint, type Region } from './model';
import { useRoutes } from './store';

const source = 'route-tools';
const hitLayers = ['route-points', 'route-pick'];

function symbol(map: MapLibre, type: 'start' | 'finish' | 'direction') {
  const canvas = document.createElement('canvas');
  const size = type === 'direction' ? 32 : 52;
  canvas.width = canvas.height = size;
  const g = canvas.getContext('2d')!;
  g.translate(size / 2, size / 2);
  if (type === 'direction') {
    g.beginPath();
    g.moveTo(-5, -9);
    g.lineTo(5, 0);
    g.lineTo(-5, 9);
    g.lineJoin = g.lineCap = 'round';
    g.strokeStyle = '#17202d';
    g.lineWidth = 7;
    g.stroke();
    g.strokeStyle = 'white';
    g.lineWidth = 4;
    g.stroke();
  } else {
    g.beginPath();
    g.arc(0, 0, 23, 0, Math.PI * 2);
    g.fillStyle = type === 'start' ? '#087955' : '#17202d';
    g.fill();
    g.lineWidth = 4;
    g.strokeStyle = g.fillStyle = 'white';
    g.stroke();
    if (type === 'start') {
      g.beginPath();
      g.moveTo(-6, -11);
      g.lineTo(11, 0);
      g.lineTo(-6, 11);
      g.fill();
    } else {
      for (let i = 0; i < 9; i += 2) g.fillRect((i % 3) * 7 - 10, Math.floor(i / 3) * 7 - 10, 7, 7);
    }
  }
  map.addImage(type, g.getImageData(0, 0, size, size), { pixelRatio: 2 });
}

export function draw(map: MapLibre, doc: Preview | null, color: string, selection: Selection | null) {
  const features: Feature<Point | LineString>[] = [];
  doc?.parts.forEach((part, p) => {
    const selected = (target: Selection['target'], i: number) =>
      selection?.target === target && selection.part === p && selection.index === i;
    part.legs.forEach((leg, index) => {
      features.push({
        type: 'Feature',
        properties: { part: p, index, mode: leg.mode, selected: selected('leg', index) },
        geometry: { type: 'LineString', coordinates: leg.line }
      });
    });
    const finish = endpoint(part);
    const closed = part.legs.length > 0 && finish.every((v, i) => Math.abs(v - part.start[i]) < 1e-7);
    for (let i = 0; i <= part.legs.length; i++) {
      const marker = i === 0 ? 'start' : i === part.legs.length ? 'finish' : '';
      features.push({
        type: 'Feature',
        properties: { part: p, index: i, marker, closed, selected: selected('point', i) },
        geometry: { type: 'Point', coordinates: endpoint(part, i) }
      });
    }
  });
  const data: FeatureCollection = { type: 'FeatureCollection', features };
  const existing = map.getSource<maplibregl.GeoJSONSource>(source);
  if (existing) {
    existing.setData(data);
    return;
  }
  map.addSource(source, { type: 'geojson', data, tolerance: 0, maxzoom: 20 });
  symbol(map, 'start');
  symbol(map, 'finish');
  symbol(map, 'direction');
  const lines: maplibregl.ExpressionSpecification = ['==', ['geometry-type'], 'LineString'];
  const layout = { 'line-cap': 'round', 'line-join': 'round' } as const;
  map.addLayer({
    id: 'route-pick',
    type: 'line',
    source,
    layout,
    filter: lines,
    paint: { 'line-width': 18, 'line-opacity': 0 }
  });
  map.addLayer({
    id: 'route-outline',
    type: 'line',
    source,
    layout,
    filter: lines,
    paint: {
      'line-width': ['case', ['get', 'selected'], 13, 9],
      'line-color': '#182234',
      'line-opacity': 0.68
    }
  });
  map.addLayer({
    id: 'route-base',
    type: 'line',
    source,
    layout,
    filter: lines,
    paint: { 'line-width': 7, 'line-color': '#fff' }
  });
  for (const manual of [false, true]) {
    map.addLayer({
      id: manual ? 'route-manual' : 'route-line',
      type: 'line',
      source,
      layout,
      filter: ['all', lines, [manual ? '==' : '!=', ['get', 'mode'], 'straight']],
      paint: { 'line-color': color, 'line-width': 5, ...(manual ? { 'line-dasharray': [2, 1.6] } : {}) }
    });
  }
  map.addLayer({
    id: 'route-arrows',
    type: 'symbol',
    source,
    filter: lines,
    layout: {
      'symbol-placement': 'line',
      'symbol-spacing': 92,
      'icon-image': 'direction',
      'icon-rotation-alignment': 'map',
      'icon-keep-upright': false
    }
  });
  map.addLayer({
    id: 'route-points',
    type: 'circle',
    source,
    filter: ['==', ['geometry-type'], 'Point'],
    paint: {
      'circle-radius': ['case', ['get', 'selected'], 11, ['==', ['get', 'marker'], ''], 6, 12],
      'circle-color': '#fff',
      'circle-stroke-color': color,
      'circle-stroke-width': 3
    }
  });
  map.addLayer({
    id: 'route-ends',
    type: 'symbol',
    source,
    filter: ['all', ['==', ['geometry-type'], 'Point'], ['!=', ['get', 'marker'], '']],
    layout: {
      'icon-image': ['get', 'marker'],
      'icon-allow-overlap': true,
      'icon-offset': [
        'case',
        ['get', 'closed'],
        ['case', ['==', ['get', 'marker'], 'start'], ['literal', [-11, 0]], ['literal', [11, 0]]],
        ['literal', [0, 0]]
      ]
    }
  });
}

export function drawCoverage(map: MapLibre, regions: Region[], color: string) {
  const id = 'route-coverage';
  const data: FeatureCollection = {
    type: 'FeatureCollection',
    features: regions.flatMap((area) =>
      coverageBounds(area).map(([[w, s], [e, n]]) => {
        return {
          type: 'Feature' as const,
          properties: { imported: !area.requestedBounds },
          geometry: {
            type: 'Polygon' as const,
            coordinates: [
              [
                [w, s],
                [e, s],
                [e, n],
                [w, n],
                [w, s]
              ]
            ]
          }
        };
      })
    )
  };
  const existing = map.getSource<maplibregl.GeoJSONSource>(id);
  if (existing) {
    existing.setData(data);
    map.setPaintProperty(id, 'fill-color', color);
    return;
  }
  if (!regions.length) return;
  map.addSource(id, { type: 'geojson', data, tolerance: 0 });
  map.addLayer(
    {
      id,
      type: 'fill',
      source: id,
      paint: { 'fill-color': color, 'fill-opacity': 0.1 }
    },
    'route-pick'
  );
  for (const imported of [false, true]) {
    map.addLayer(
      {
        id: imported ? 'route-import-bounds' : 'route-download-bounds',
        type: 'line',
        source: id,
        filter: ['==', ['get', 'imported'], imported],
        paint: { 'line-color': '#087955', 'line-width': 3, ...(imported ? { 'line-dasharray': [3, 2] } : {}) }
      },
      'route-pick'
    );
  }
}

export function locate(map: MapLibre, bounds: [Coord, Coord] | null, area = false) {
  if (!bounds) return;
  const inset = Math.min(110, map.getCanvas().clientHeight / 4, map.getCanvas().clientWidth / 4);
  map.fitBounds(bounds, {
    padding: area ? inset : { top: 130, bottom: 155, left: 65, right: 80 },
    maxZoom: 17,
    duration: 450
  });
}

function hit(map: MapLibre, at: maplibregl.Point): Selection | null {
  if (!map.getLayer(hitLayers[0])) return null;
  const features = map.queryRenderedFeatures(at, { layers: hitLayers });
  const item = features.find((f) => f.layer.id === hitLayers[0]) ?? features[0];
  if (!item) return null;
  return {
    target: item.layer.id === hitLayers[0] ? 'point' : 'leg',
    part: item.properties.part,
    index: item.properties.index
  };
}

export function addPoint(xy: Coord, straight = false) {
  const { mode, profile, change, calculating } = useRoutes.getState();
  if (!calculating) void change({ action: 'add', xy, mode: straight ? 'straight' : mode, profile });
}

export function interactions(map: MapLibre) {
  const canvas = map.getCanvas();
  map.doubleClickZoom.disable();
  canvas.setAttribute(
    'aria-label',
    'Route map. Arrow keys pan, Space adds a point. Use square brackets to select waypoints and segments.'
  );
  let active: { from: maplibregl.Point; item: Selection | null; moved: boolean } | null = null;
  const handle = document.createElement('div');
  handle.className = 'rt-drag';
  const ghost = new maplibregl.Marker({ element: handle });
  function cancel() {
    active = null;
    ghost.remove();
    canvas.style.cursor = 'crosshair';
  }
  function down(e: maplibregl.MapMouseEvent) {
    if (e.originalEvent.button !== 0 || useRoutes.getState().calculating) return;
    const item = hit(map, e.point);
    active = { from: e.point, item, moved: false };
    if (item) e.preventDefault();
  }
  function point(e: MouseEvent) {
    const box = canvas.getBoundingClientRect();
    // MapLibre uses CSS pixels even on HiDPI displays and while the frame resizes.
    return new maplibregl.Point(
      ((e.clientX - box.left) * canvas.clientWidth) / box.width,
      ((e.clientY - box.top) * canvas.clientHeight) / box.height
    );
  }
  function coord(pt: maplibregl.Point) {
    return map.unproject(pt).wrap().toArray() as Coord;
  }
  function move(e: MouseEvent) {
    if (!active) return;
    const pt = point(e);
    if (active.from.dist(pt) > 4) active.moved = true;
    if (active.moved && active.item) {
      canvas.style.cursor = 'grabbing';
      ghost.setLngLat(coord(pt)).addTo(map);
    }
  }
  function up(e: MouseEvent) {
    if (!active || e.button !== 0) return;
    const { item, moved, from } = active;
    const pt = point(e);
    const xy = coord(pt);
    cancel();
    if (pt.x < 0 || pt.y < 0 || pt.x > canvas.clientWidth || pt.y > canvas.clientHeight) return;
    const { change, calculating } = useRoutes.getState();
    if (calculating) return;
    if (moved || pt.dist(from) > 4) {
      if (item?.target === 'point') void change({ action: 'move', ...item, xy });
      if (item?.target === 'leg') void change({ action: 'insert', ...item, origin: coord(from), xy });
    } else if (item) {
      if (e.shiftKey && item.target === 'point') void change({ action: 'delete', ...item });
      else useRoutes.setState({ selection: item });
    } else addPoint(xy, e.ctrlKey || e.altKey);
  }
  function hover(e: maplibregl.MapMouseEvent) {
    if (!active) canvas.style.cursor = hit(map, e.point) ? 'grab' : 'crosshair';
  }
  function menu(e: maplibregl.MapMouseEvent) {
    e.preventDefault();
    useRoutes.setState({ selection: hit(map, e.point) });
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' && active) {
      cancel();
      e.preventDefault();
    }
    if (e.target === canvas && (e.key === '[' || e.key === ']')) {
      const { maker, selection, calculating } = useRoutes.getState();
      if (!maker || calculating) return;
      e.preventDefault();
      const choices: Selection[] = [];
      maker.parts.forEach((part, p) => {
        choices.push({ part: p, target: 'point', index: 0 });
        part.legs.forEach((_, index) => {
          choices.push({ part: p, target: 'leg', index });
          choices.push({ part: p, target: 'point', index: index + 1 });
        });
      });
      const i = choices.findIndex(
        (a) => a.part === selection?.part && a.index === selection.index && a.target === selection.target
      );
      const step = e.key === ']' ? 1 : -1;
      const next = choices[((i < 0 && step < 0 ? 0 : i) + step + choices.length) % choices.length];
      useRoutes.setState({ selection: next });
      const part = maker.parts[next.part];
      const line = part.legs[next.index]?.line;
      const at = next.target === 'leg' ? line[Math.floor(line.length / 2)] : endpoint(part, next.index);
      if (!map.getBounds().contains(at)) map.panTo(at);
    }
    if (e.code === 'Space' && e.target === canvas) {
      e.preventDefault();
      addPoint(map.getCenter().wrap().toArray() as Coord, e.altKey);
    }
  }
  canvas.style.cursor = 'crosshair';
  map.on('mousedown', down);
  map.on('mousemove', hover);
  map.on('contextmenu', menu);
  window.addEventListener('mousemove', move);
  window.addEventListener('mouseup', up);
  window.addEventListener('blur', cancel);
  window.addEventListener('keydown', key, true);
  return () => {
    cancel();
    map.off('mousedown', down);
    map.off('mousemove', hover);
    map.off('contextmenu', menu);
    window.removeEventListener('mousemove', move);
    window.removeEventListener('mouseup', up);
    window.removeEventListener('blur', cancel);
    window.removeEventListener('keydown', key, true);
  };
}
