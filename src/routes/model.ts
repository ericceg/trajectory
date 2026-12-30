export type Coord = [number, number];
export type Profile = 'foot' | 'hike' | 'bike';
export type Tool = 'follow' | 'straight';
export type Kind = 'track' | 'route' | 'activity' | 'course';
export type Metadata = Record<string, string>;
export const formats: Record<Kind, string> = {
  track: 'GPX Track',
  route: 'GPX Route',
  course: 'FIT Course',
  activity: 'FIT Activity'
};
export const profiles: Record<Profile, string> = {
  foot: 'Walk / Run',
  hike: 'Hike',
  bike: 'Cycle'
};
export const units = (m: number, miles: boolean) =>
  (m / (miles ? 1609.344 : 1000)).toFixed(2) + (miles ? ' mi' : ' km');
export interface Leg {
  line: Coord[];
  mode: Tool | 'original';
  profile: Profile;
}
export interface Part {
  start: Coord;
  title: string | null;
  track: number;
  legs: Leg[];
}
export interface Stats {
  count: number;
  distance: number;
  elevationCount: number;
  timeCount: number;
  min: number | null;
  max: number | null;
  gain: number;
  loss: number;
  profile: [number, number, number, number, number][];
  sensors: string[];
  duration: number | null;
}
export interface Preview {
  id: number;
  filename: string;
  kind: Kind | 'draft';
  parts: Part[];
  stats: Stats;
  bounds: [Coord, Coord] | null;
  metadata: Metadata;
  extras: string[];
  edited: boolean;
}
export type Bounds = [Coord, Coord];
export interface Section {
  bounds: Bounds;
  source: string | null;
  bytes: number;
}
export interface Region {
  sections: Section[];
  descriptorBytes: number;
  grouped: boolean;
  id: string;
  name: string;
  bounds: [Coord, Coord];
  requestedBounds: [Coord, Coord] | null;
}
export const areaBounds = (region: Region) => region.requestedBounds ?? region.bounds;
export type Index = { part: number; index: number };
export type Selection = Index & { target: 'point' | 'leg' };
export type Edit =
  | { action: 'add'; xy: Coord; mode: Tool; profile: Profile }
  | ({ action: 'move'; xy: Coord } & Index)
  | ({ action: 'insert'; xy: Coord; origin: Coord } & Index)
  | ({ action: 'delete' } & Index)
  | ({ action: 'change'; mode: Tool; profile: Profile } & Index)
  | { action: 'reverse' | 'return' | 'recalculate' }
  | { action: 'close'; mode: Tool; profile: Profile };

export function endpoint(part: Part, index = part.legs.length): Coord {
  if (!index) return part.start;
  const line = part.legs[index - 1].line;
  return line[line.length - 1];
}

export const measurements: Metadata = {
  elevation: 'Elevation',
  time: 'Point timestamps',
  heartRate: 'Heart rate',
  cadence: 'Cadence',
  power: 'Power',
  speed: 'Speed',
  temperature: 'Temperature',
  other: 'Other sensors'
};
export type Report = Record<'retained' | 'removed' | 'modified' | 'generated' | 'warnings', string[]>;

export const fieldLabels: Metadata = {
  name: 'Route / course name',
  activityName: 'Activity name',
  description: 'Description',
  author: 'Author',
  creator: 'Creator',
  sport: 'Sport',
  subSport: 'Sub-sport',
  dateTime: 'Date and time',
  keywords: 'Keywords',
  device: 'Device name',
  manufacturer: 'Manufacturer ID',
  product: 'Product ID',
  serial: 'Serial number',
  comment: 'Comment',
  source: 'Source'
};

export const labelFor = (key: string) => fieldLabels[key] || measurements[key] || key.replace(/^tag\./, '');

export function completed(area: Region) {
  return area.sections.filter((s) => s.source !== null).length;
}

export function coverageBounds(area: Region): Bounds[] {
  if (!area.grouped || completed(area) === area.sections.length) return [areaBounds(area)];
  return area.sections.flatMap((s) => (s.source ? [s.bounds] : []));
}

export const formatBytes = (n: number) =>
  n < 1024 ? n + ' B' : n < 1048576 ? (n / 1024).toFixed(1) + ' KiB' : (n / 1048576).toFixed(2) + ' MiB';

// A shared cache file is reclaimed once, only when all of its owners go.
export function recoveredBytes(regions: Region[], selected: Set<string>) {
  const retained = new Set<string>();
  const sizes = new Map<string, number>();
  let n = 0;
  for (const area of regions) {
    const removing = selected.has(area.id);
    if (removing) n += area.descriptorBytes;
    for (const { source, bytes } of area.sections) {
      if (!source) continue;
      if (removing) sizes.set(source, bytes);
      else retained.add(source);
    }
  }
  for (const [key, size] of sizes) if (!retained.has(key)) n += size;
  return n;
}

export function dimensions([[w, s], [e, n]]: Bounds) {
  const width = (e - w) * 111.2 * Math.cos(((s + n) * Math.PI) / 360);
  const height = (n - s) * 111.2;
  return { width, height, area: width * height };
}

export function rectangle(a: Coord, b: Coord, square: boolean): Bounds {
  const dy = b[1] - a[1];
  const lng = square
    ? a[0] + ((b[0] < a[0] ? -1 : 1) * Math.abs(dy)) / Math.cos(((a[1] + b[1]) * Math.PI) / 360)
    : b[0];
  return [
    [Math.min(a[0], lng), Math.min(a[1], b[1])],
    [Math.max(a[0], lng), Math.max(a[1], b[1])]
  ];
}
