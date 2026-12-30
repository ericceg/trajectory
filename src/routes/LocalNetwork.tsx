import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { GeoJSONSource } from 'maplibre-gl';
import type { FeatureCollection, MultiLineString } from 'geojson';
import { useAppStore } from '@/store/useAppStore';
import type { MapRef } from './Controls';
import type { Coord, Region } from './model';
import { useRoutes } from './store';

type Overlay = { lines: [Coord, Coord, number][]; truncated: boolean };
const source = 'local-network';

// Coalesce move events and discard out-of-date replies. Keep one collection
// per class instead of thousands of individual MapLibre features.
export function useLocalNetwork(mapRef: MapRef, regions: Region[], enabled: boolean) {
  const [status, setStatus] = useState('');
  const dark = useAppStore((s) => s.settings?.darkMode);
  const downloading = useRoutes((s) => s.download?.running);
  useEffect(() => {
    const map = mapRef.current;
    if (!map || !enabled) return;
    let timer: number;
    let revision = 0;
    const colors = dark ? ['#b5bfd1', '#71d9b0', '#ffb579'] : ['#64748b', '#047857', '#b45309'];
    function paint({ lines, truncated }: Overlay) {
      if (!map?.getLayer('paper')) return;
      const data: FeatureCollection<MultiLineString> = {
        type: 'FeatureCollection',
        features: colors.map((_, i) => ({
          type: 'Feature',
          properties: { kind: i },
          geometry: { type: 'MultiLineString', coordinates: [] }
        }))
      };
      for (const [a, b, kind] of lines) data.features[kind].geometry.coordinates.push([a, b]);
      map.setPaintProperty('paper', 'background-color', dark ? '#18202b' : '#eef1ed');
      const old = map.getSource<GeoJSONSource>(source);
      if (old) old.setData(data);
      else
        map.addSource(source, {
          type: 'geojson',
          data,
          maxzoom: 19,
          tolerance: 0,
          attribution:
            '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors'
        });
      colors.forEach((color, kind) => {
        const id = source + kind;
        if (map.getLayer(id)) map.setPaintProperty(id, 'line-color', color);
        else
          map.addLayer(
            {
              id,
              source,
              type: 'line',
              filter: ['==', ['get', 'kind'], kind],
              layout: { 'line-cap': 'round' },
              paint: {
                'line-color': color,
                'line-width': kind ? 2 : 3,
                ...(kind === 2 ? { 'line-dasharray': [2, 2] } : {})
              }
            },
            map.getLayer('route-pick') ? 'route-pick' : undefined
          );
      });
      setStatus(
        truncated
          ? 'Zoom in for all paths'
          : lines.length
            ? 'Roads · Trails · Dashed T4–T6'
            : 'No saved paths here'
      );
    }
    const refresh = () => {
      const current = ++revision;
      window.clearTimeout(timer);
      if (!map.getLayer('paper')) return;
      if (downloading) {
        setStatus('Updating after download');
        return;
      }
      if (map.getZoom() < 10 || !regions.length) {
        paint({ lines: [], truncated: !!regions.length });
        return;
      }
      const view = map.getBounds();
      const bounds = [
        [Math.max(-180, view.getWest()), view.getSouth()],
        [Math.min(180, view.getEast()), view.getNorth()]
      ];
      timer = window.setTimeout(async () => {
        setStatus('Loading paths…');
        try {
          const overlay = await invoke<Overlay>('route_overlay', { bounds });
          if (current === revision) paint(overlay);
        } catch (err) {
          if (current === revision) setStatus(String(err));
        }
      }, 140);
    };
    map.on('style.load', refresh);
    map.on('moveend', refresh);
    map.on('resize', refresh);
    refresh();
    return () => {
      revision++;
      window.clearTimeout(timer);
      map.off('style.load', refresh);
      map.off('moveend', refresh);
      map.off('resize', refresh);
    };
  }, [mapRef, regions, dark, downloading, enabled]);
  if (!enabled) return null;
  return (
    <div className="rt-float pointer-events-none absolute bottom-1 left-3 z-[4] max-w-[65%] truncate px-2 py-0.5 text-xs">
      Offline · {status}
    </div>
  );
}
