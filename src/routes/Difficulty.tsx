import { useState } from 'react';
import { Mountain, TriangleAlert } from 'lucide-react';
import { Modal } from './Controls';
import { saveGrade, useRoutes } from './store';

const levels = [
  ['Strolling', 'Easy walking on a simple path.'],
  ['Hiking', 'Generally easy paths on gentle terrain.'],
  ['Mountain hiking', 'Uneven ground and steeper slopes. Sure-footedness needed.'],
  ['Demanding mountain hiking', 'Exposed passages, scree or cables. You may need your hands for balance.'],
  ['Alpine hiking', 'Faint tracks, steep exposed ground and scrambling. Alpine experience required.'],
  ['Demanding alpine hiking', 'Often unmarked. Severe exposure, rock scrambling and possible steep snow.'],
  [
    'Difficult alpine hiking',
    'Often trackless. Highly exposed climbing and serious fall hazards. Specialist skills required.'
  ]
];
const grade = (value: number) => (value ? 'T' + value : 'Strolling');

export function Difficulty({ review = false }: { review?: boolean }) {
  const { hikeLimit, change, calculating, maker, failed } = useRoutes();
  const [open, setOpen] = useState(false);
  const [level, setLevel] = useState(hikeLimit);
  const [recalculate, setRecalculate] = useState(false);
  const existing = maker?.parts.some((p) => p.legs.some((l) => l.mode === 'follow' && l.profile === 'hike'));
  const close = () => setOpen(false);
  return (
    <>
      <button
        className={review ? 'rt-primary' : 'rt-tool text-accent'}
        disabled={calculating}
        title="Maximum hiking difficulty"
        onClick={() => {
          setLevel(hikeLimit);
          setRecalculate(false);
          setOpen(true);
        }}
      >
        {review ? 'Review hiking difficulty' : 'Max ' + grade(hikeLimit)}
      </button>
      {open && (
        <Modal title="Maximum hiking difficulty" onClose={close}>
          <div className="space-y-3 overflow-auto p-5 text-sm">
            <label className="rt-label">
              Hike · OpenStreetMap SAC scale
              <select
                className="rt-input"
                aria-label="Maximum grade"
                value={level}
                onChange={(e) => setLevel(+e.target.value)}
              >
                {levels.map(([name], i) => (
                  <option key={name} value={i}>
                    {i ? grade(i) + ' · ' : ''}
                    {name}
                    {i === 3 && ' (default)'}
                  </option>
                ))}
              </select>
            </label>
            <div className="flex gap-2 rounded-lg border border-border bg-bg p-3">
              <Mountain className="shrink-0 text-accent" size={18} />
              <div>
                <strong>{levels[level][0]}</strong>
                <p>{levels[level][1]}</p>
              </div>
            </div>
            {level >= 4 && (
              <div
                className="flex gap-2 rounded-lg border border-amber-500/50 bg-amber-500/10 p-3"
                role="alert"
              >
                <TriangleAlert size={18} className="shrink-0" />
                <p>
                  <strong>Technical alpine terrain.</strong> Routes may have unprotected drops and require
                  climbing skills or equipment. Check weather, local closures, conditions and your experience
                  before setting out.
                </p>
              </div>
            )}
            <p className="text-xs leading-relaxed text-muted">
              This limit applies to mapped grades. Ungraded paths remain available and can be dangerous.
              Visibility and markings vary independently. The setting is saved on this device.
            </p>
            {existing && !review && (
              <label className="flex cursor-pointer items-center gap-2 text-xs">
                <input
                  type="checkbox"
                  checked={recalculate}
                  onChange={(e) => setRecalculate(e.target.checked)}
                />
                Recalculate existing Hike segments now
              </label>
            )}
            <div className="flex justify-end gap-2 pt-1">
              <button className="rt-secondary" onClick={close}>
                Cancel
              </button>
              <button
                className="rt-primary"
                onClick={() => {
                  saveGrade(level);
                  close();
                  if (review && failed) void change(failed);
                  else if (recalculate) void change({ action: 'recalculate' });
                }}
              >
                {level >= 4 ? 'Enable up to ' + grade(level) : 'Apply'}
                {review && ' & retry'}
              </button>
            </div>
          </div>
        </Modal>
      )}
    </>
  );
}
