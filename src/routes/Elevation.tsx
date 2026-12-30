import { useEffect, useRef, useState } from 'react';
import maplibregl from 'maplibre-gl';
import { ChevronDown, ChevronUp, Mountain } from 'lucide-react';
import type { MapRef } from './Controls';
import { units, type Stats } from './model';
import { useRoutes } from './store';

export function RouteStats({ stats, mapRef, maker }: { stats: Stats; mapRef: MapRef; maker: boolean }) {
  const miles = useRoutes((s) => s.miles);
  const [expanded, setExpanded] = useState(true);
  const [focus, setFocus] = useState<number>();
  const current = focus === undefined ? null : stats.profile[focus];
  const marker = useRef<maplibregl.Marker>();
  const { min, max, profile } = stats;
  useEffect(() => {
    if (!mapRef.current || !current) return;
    if (!marker.current) {
      const el = document.createElement('div');
      el.className = 'rt-drag';
      marker.current = new maplibregl.Marker({ element: el });
    }
    marker.current.setLngLat([current[2], current[3]]).addTo(mapRef.current);
    return () => {
      marker.current?.remove();
    };
  }, [mapRef, current]);
  const x = (v: number) => (v / (stats.distance || 1)) * 420;
  const y = (v: number) => 58 - ((v - (min ?? 0)) / ((max ?? 0) - (min ?? 0) || 1)) * 52;
  const elev = (v: number) => Math.round(v) + ' m';
  const path = expanded
    ? profile.map(([d, h, , , i], j) => (profile[j - 1]?.[4] === i ? 'L' : 'M') + x(d) + ',' + y(h)).join(' ')
    : '';
  const heights = min !== null && max !== null;
  return (
    <div className="rt-float absolute bottom-7 left-3 z-[3] max-w-[calc(100%-6rem)] px-4 py-3">
      <div className="flex items-center gap-4">
        <button
          className="text-left"
          title="Switch kilometers and miles"
          onClick={() => useRoutes.setState({ miles: !miles })}
        >
          <div className="text-[11px] font-medium uppercase tracking-wider text-muted">Distance</div>
          <div className="whitespace-nowrap text-xl font-semibold tabular-nums">
            {units(stats.distance, miles)}
          </div>
        </button>
        {heights ? (
          <button
            className="flex items-center gap-3 border-l border-border pl-3 text-left"
            onClick={() => {
              setFocus(undefined);
              setExpanded(!expanded);
            }}
            aria-expanded={expanded}
            aria-label="Elevation profile"
          >
            <Mountain size={18} className="text-accent" />
            <span className="text-xs">
              <span className="block text-muted">Gain / loss</span>
              <strong className="text-sm">
                +{elev(stats.gain)} / −{elev(stats.loss)}
              </strong>
            </span>
            <span className="text-xs">
              <span className="block text-muted">Min / max</span>
              <strong className="text-sm">
                {elev(min)} / {elev(max)}
              </strong>
            </span>
            {expanded ? <ChevronDown size={16} /> : <ChevronUp size={16} />}
          </button>
        ) : (
          maker && (
            <span className="border-l border-border pl-4 text-xs text-muted">
              {stats.count === 1 ? 'Place the next point' : stats.count.toLocaleString() + ' coordinates'}
            </span>
          )
        )}
      </div>
      {expanded && heights && (
        <div className="mt-2 w-[420px] max-w-full border-t border-border pt-1">
          <svg
            className="h-16 w-full cursor-crosshair"
            viewBox="0 0 420 64"
            preserveAspectRatio="none"
            role="slider"
            aria-label="Elevation by distance"
            tabIndex={0}
            aria-valuemin={0}
            aria-valuemax={profile.length - 1}
            aria-valuenow={focus ?? 0}
            onKeyDown={(e) => {
              if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
                e.preventDefault();
                setFocus(
                  Math.min(profile.length - 1, Math.max(0, (focus ?? 0) + (e.key === 'ArrowLeft' ? -1 : 1)))
                );
              }
            }}
            onBlur={() => setFocus(undefined)}
            onMouseLeave={() => setFocus(undefined)}
            onMouseMove={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              const target = ((e.clientX - r.left) / r.width) * stats.distance;
              let best = 0;
              for (let i = 1; i < profile.length; i++) {
                if (Math.abs(profile[i][0] - target) < Math.abs(profile[best][0] - target)) best = i;
              }
              setFocus(best);
            }}
          >
            <path d={path} className="stroke-accent" strokeWidth="2" fill="none" />
            {stats.elevationCount < 120 &&
              profile.map(([d, h], i) => (
                <circle key={i} cx={x(d)} cy={y(h)} r="2" className="fill-accent" />
              ))}
            {current && (
              <g>
                <line x1={x(current[0])} x2={x(current[0])} y2="64" className="stroke-muted" />
                <circle cx={x(current[0])} cy={y(current[1])} r="4" className="fill-accent stroke-panel" />
              </g>
            )}
          </svg>
          <div className="flex justify-between text-[11px] text-muted">
            <span>{stats.elevationCount < stats.count ? 'Partial elevation' : 'Elevation'}</span>
            <span>{current ? units(current[0], miles) + ' · ' + elev(current[1]) : 'Hover to locate'}</span>
          </div>
        </div>
      )}
    </div>
  );
}
