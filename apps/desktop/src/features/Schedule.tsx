import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent } from 'react';
import { ArrowDown, ArrowUp, ChevronLeft, ChevronRight, History, ListChecks, Minus, Plus, Redo2, Undo2 } from 'lucide-react';
import { errorMessage } from '../api';
import { useActions } from '../components/ui';
import { useLanguage } from '../i18n';
import type { CustomMenu, Zoom } from '../menus';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import { ZoomSelect } from './MenuViews';
import { dateOf, iso, month, scheduleConfig, scheduleRows, today, type Item, type ScheduleRow } from './scheduleModel';
import './schedule.css';

type Dates = { start: number; end: number };
type Edit = { id: string; before: Dates; after: Dates };
type Drag = Dates & { id: string; mode: 'start' | 'end' | 'move' | 'new'; x: number; scroll: number };
type Props = {
  menu: Pick<CustomMenu, 'layout' | 'fields' | 'layoutConfig'>; items: Item[];
  open?: (id: string) => void; create?: (start: number, end: number) => void;
  update?: (id: string, start: number, end: number) => Promise<void>;
  reorder?: (order: string[]) => Promise<void>;
  related?: (kind: 'todo' | 'task', id: string) => void;
};

function describe(row: ScheduleRow) {
  return [row.title, row.subtitle, row.status, row.assignee, row.valid && iso(row.start!) + ' – ' + iso(row.end!),
    row.progress !== undefined && row.progress + '%'].filter(Boolean).join(' · ');
}

function Calendar({ rows, first, now, open, create }: {
  rows: ScheduleRow[]; first: number; now: number; open: Props['open']; create: Props['create'];
}) {
  const { language } = useLanguage();
  const text = useKnowledgeLanguage();
  const beginning = first - dateOf(first).getUTCDay();
  const days = Math.ceil((month(first, 1) - beginning) / 7) * 7;
  const weekday = new Intl.DateTimeFormat(language, { weekday: 'short', timeZone: 'UTC' });
  return <div className="calendar-scroll">
    <div className="calendar-grid">
      {Array.from({ length: 7 }, (_, i) => <strong key={i}>{weekday.format(dateOf(beginning + i))}</strong>)}
      {Array.from({ length: days }, (_, i) => {
        const day = beginning + i;
        return <div key={day} className="calendar-day" data-outside={month(day) !== first} aria-current={day === now ? 'date' : undefined}>
          <button type="button" title={iso(day)} disabled={!create} onClick={() => create?.(day, day)}>{dateOf(day).getUTCDate()}{create && <Plus size={12} />}</button>
          {rows.filter(row => row.valid && row.start! <= day && row.end! >= day).map(row =>
            <button type="button" className="calendar-event" key={row.id} title={describe(row)} style={{ borderColor: row.color }}
              onClick={() => open?.(row.id)}>{row.milestone && '◆ '}{row.conflict && '⚠ '}{row.group && row.group + ' · '}{row.title}</button>)}
        </div>;
      })}
    </div>
    {rows.some(row => !row.valid) && <div className="button-row"><strong>{text('Check dates', '날짜 확인')}</strong>
      {rows.filter(row => !row.valid).map(row => <button type="button" key={row.id} className="text-button" onClick={() => open?.(row.id)}>{row.title}</button>)}</div>}
  </div>;
}

export function Schedule({ menu, items, open, create, update, reorder, related }: Props) {
  const { language, t } = useLanguage();
  const text = useKnowledgeLanguage();
  const { notice } = useActions();
  const config = scheduleConfig(menu.fields, menu.layoutConfig);
  const calendar = menu.layout === 'calendar';
  const [now, setNow] = useState(today);
  useEffect(() => {
    const timer = setInterval(() => setNow(today()), 60000);
    return () => clearInterval(timer);
  }, []);
  const [focus, setFocus] = useState<number>();
  const [zoom, setZoom] = useState<Zoom>(config.defaultZoom ?? 'day');
  const [scale, setScale] = useState(1);
  const [busy, setBusy] = useState(false);
  const [undo, setUndo] = useState<Edit[]>([]);
  const [redo, setRedo] = useState<Edit[]>([]);
  const [drag, setDrag] = useState<Drag>();
  const [delta, setDelta] = useState(0);
  const scroll = useRef<HTMLDivElement>(null);
  const initial = useRef(false);
  const editable = !!config.startField && config.editable !== false && !busy;
  const rows = scheduleRows(items, config);
  const first = month(focus ?? now);
  const unit = { day: 42, week: 14, month: 5 }[zoom] * scale;
  const span = { day: 2, week: 6, month: 18 }[zoom];
  const from = month(first, -span);
  const until = month(first, span + 2);
  const width = (until - from) * unit;
  const position = (day: number) => (day - from) * unit;
  const target = focus ?? now;
  useLayoutEffect(() => {
    if (scroll.current) scroll.current.scrollLeft = (target - from - (zoom === 'day' ? 3 : 7)) * unit;
  }, [target, from, unit, zoom, calendar]);
  useEffect(() => {
    if (initial.current || !rows.length) return;
    initial.current = true;
    const firstVisible = calendar ? month(now) : now - 3;
    const lastVisible = calendar ? month(now, 1) : now + 5;
    if (rows.some(row => row.valid && row.start! < lastVisible && row.end! >= firstVisible)) return;
    const nearest = rows.filter(r => r.valid).sort((a, b) => Math.abs(a.start! - now) - Math.abs(b.start! - now))[0];
    if (nearest) setFocus(current => current ?? nearest.start);
  }, [rows, now, calendar]);
  const seek = (day: number) => {
    if (day === target && scroll.current) scroll.current.scrollLeft = position(day - 3);
    setFocus(day);
  };
  const apply = async (edit: Edit, action: 'edit' | 'undo' | 'redo') => {
    if (!editable || !update) return;
    const value = action === 'undo' ? edit.before : edit.after;
    const expected = action === 'undo' ? edit.after : edit.before;
    const row = rows.find(row => row.id === edit.id);
    if (row?.start !== expected.start || row.end !== expected.end) return notice(t('revisionConflict'), true);
    setBusy(true);
    try {
      await update(edit.id, value.start, value.end);
      setUndo(action === 'undo' ? undo.slice(0, -1) : [...undo.slice(-49), edit]);
      setRedo(action === 'undo' ? [...redo, edit] : action === 'redo' ? redo.slice(0, -1) : []);
    } catch (reason) { notice(errorMessage(reason), true); }
    finally { setBusy(false); }
  };
  const moveRow = async (index: number, step: number) => {
    if (!reorder) return;
    const order = rows.map(row => row.id);
    order.splice(index + step, 0, order.splice(index, 1)[0]);
    setBusy(true);
    try { await reorder(order); } catch (reason) { notice(errorMessage(reason), true); }
    finally { setBusy(false); }
  };
  const begin = (event: PointerEvent<HTMLDivElement>, row?: ScheduleRow) => {
    if (event.button !== 0 || !event.isPrimary || !editable) return;
    const element = event.target as HTMLElement;
    const mode = element.closest<HTMLElement>('[data-drag]')?.dataset.drag as Drag['mode'] | undefined;
    if ((mode && (!update || !row?.valid)) || (!mode && !create)) return;
    const day = from + Math.floor((event.clientX - event.currentTarget.getBoundingClientRect().left) / unit);
    event.currentTarget.setPointerCapture(event.pointerId);
    setDelta(0);
    setDrag({ id: row?.id ?? '', mode: mode ?? 'new', x: event.clientX, scroll: scroll.current?.scrollLeft ?? 0,
      start: mode ? row!.start! : day, end: mode ? row!.end! : day });
  };
  const shift = (event: PointerEvent) => drag ? Math.round((event.clientX - drag.x + (scroll.current?.scrollLeft ?? 0) - drag.scroll) / unit) : 0;
  const range = (d: Drag, days: number): Dates => {
    if (d.mode === 'move') return { start: d.start + days, end: d.end + days };
    if (d.mode === 'start') return { start: Math.min(d.start + days, d.end), end: d.end };
    if (d.mode === 'end') return { start: d.start, end: Math.max(d.start, d.end + days) };
    return { start: d.start + Math.min(0, days), end: d.start + (config.endField ? Math.max(0, days) : Math.min(0, days)) };
  };
  const finish = (event: PointerEvent) => {
    if (!drag) return;
    const { start, end, id } = drag;
    const after = range(drag, shift(event));
    setDrag(undefined);
    if (drag.mode === 'new') create?.(after.start, after.end);
    else if (start === after.start && end === after.end) open?.(id);
    else void apply({ id, before: { start, end }, after }, 'edit');
  };
  const ticks = [];
  for (let day = from; day < until;) {
    const date = dateOf(day);
    const next = zoom === 'day' ? day + 1 : zoom === 'week' ? day + 7 - ((date.getUTCDay() + 6) % 7) : month(day, 1);
    const label = zoom === 'month' ? iso(day).slice(0, 7) : zoom === 'week' || date.getUTCDate() === 1 ? iso(day).slice(5).replace('-', '/') : date.getUTCDate();
    ticks.push(<span key={day} title={iso(day)} aria-current={now >= day && now < next ? 'date' : undefined}
      style={{ width: (next - day) * unit }}>{label}</span>);
    day = next;
  }
  const indices = new Map(rows.map((row, index) => [row.id, index]));
  const title = new Intl.DateTimeFormat(language, { year: 'numeric', month: 'long', timeZone: 'UTC' }).format(dateOf(first));
  const dates = drag && range(drag, delta);
  const canOrder = rows.length > 1 && editable && reorder && !config.sortField && !config.groupField && !rows.some(row => row.depth);
  const todayLabel = text('Today', '오늘');
  return <section className="schedule">
    <div className="schedule-toolbar button-row">
      <button type="button" className="button secondary compact" onClick={() => seek(now)}>{todayLabel}</button>
      <button type="button" className="icon-button small" aria-label={text('Previous month', '이전 달')} onClick={() => seek(month(first, -1))}><ChevronLeft size={16} /></button>
      <strong>{title}</strong>
      <button type="button" className="icon-button small" aria-label={text('Next month', '다음 달')} onClick={() => seek(month(first, 1))}><ChevronRight size={16} /></button>
      {!calendar && <>
        <ZoomSelect value={zoom} change={setZoom} />
        <button type="button" className="icon-button small" aria-label={text('Zoom out', '축소')} disabled={scale <= .75} onClick={() => setScale(scale - .25)}><Minus size={14} /></button>
        <button type="button" className="icon-button small" aria-label={text('Zoom in', '확대')} disabled={scale >= 2} onClick={() => setScale(scale + .25)}><Plus size={14} /></button>
        {update && config.editable !== false && <>
          <button type="button" className="icon-button small" aria-label={text('Undo date change', '일정 변경 실행 취소')} disabled={busy || !undo.length} onClick={() => void apply(undo.at(-1)!, 'undo')}><Undo2 size={15} /></button>
          <button type="button" className="icon-button small" aria-label={text('Redo date change', '일정 변경 다시 실행')} disabled={busy || !redo.length} onClick={() => void apply(redo.at(-1)!, 'redo')}><Redo2 size={15} /></button>
        </>}
      </>}
      {editable && create && <button type="button" className="button primary compact schedule-add" onClick={() => create(target, target)}><Plus size={14} />{text('Add', '추가')}</button>}
    </div>
    {calendar ? <Calendar rows={rows} first={first} now={now} open={open} create={editable ? create : undefined} /> :
    <div ref={scroll} className="gantt-scroll" onPointerMove={e => { if (drag) setDelta(shift(e)); }} onPointerUp={finish} onPointerCancel={() => setDrag(undefined)}>
      <div className="gantt-plane" style={{ '--width': width + 'px', '--unit': unit + 'px' } as React.CSSProperties}>
        <div className="gantt-heading"><strong className="gantt-name">{text('Task', '작업명')}</strong><div className="gantt-dates">{ticks}</div></div>
        {now >= from && now < until && <div className="gantt-today" style={{ left: 'calc(var(--name) + ' + position(now) + 'px)' }} />}
        {rows.map((row, i) => {
          const active = drag?.id === row.id && drag.mode !== 'new' ? dates : undefined;
          const start = active?.start ?? row.start!;
          const end = active?.end ?? row.end!;
          const visible = row.valid && end >= from && start < until;
          const group = config.groupField && (row.group || text('Unassigned', '미지정'));
          return <div className="gantt-row" data-group-start={!!group && row.group !== rows[i - 1]?.group} key={row.id}>
            <div className="gantt-name">
              {canOrder && <div className="schedule-order">{[-1, 1].map(step =>
                <button type="button" key={step} disabled={!rows[i + step]} aria-label={(step < 0 ? text('Move up', '위로') : text('Move down', '아래로')) + ' ' + row.title}
                  onClick={() => void moveRow(i, step)}>{step < 0 ? <ArrowUp size={12} /> : <ArrowDown size={12} />}</button>)}</div>}
              <button type="button" className="schedule-title" title={describe(row)} style={{ paddingLeft: Math.min(row.depth, 4) * 10 }}
                onClick={() => open?.(row.id)}>
                <strong>{row.depth > 0 && '↳ '}{row.title}</strong>
                <small>{[group, row.subtitle, group !== row.status && row.status, row.progress !== undefined && row.progress + '%'].filter(Boolean).join(' · ')}</small>
              </button>
              {row.conflict && <span title={text('Overlapping assignment or predecessor', '담당자 일정 또는 선행 작업과 충돌')}>⚠</span>}
              {row.todo && related && <button type="button" className="icon-button small" title={t('todo')} onClick={() => related('todo', row.todo)}><ListChecks size={14} /></button>}
              {row.task && related && <button type="button" className="icon-button small" title={t('task')} onClick={() => related('task', row.task)}><History size={14} /></button>}
              {!visible && <button type="button" className="text-button" onClick={() => row.valid ? seek(start) : open?.(row.id)}>{row.valid ? '↗' : text('Dates?', '날짜 확인')}</button>}
            </div>
            <div className="gantt-lane" onPointerDown={event => begin(event, row)}>
              {visible && <button type="button" data-drag="move" className="gantt-bar" data-editable={!!update && editable} aria-label={describe(row)} title={describe(row)}
                onClick={event => { if (!event.detail || !editable || !update) open?.(row.id); }}
                style={{ left: position(start), width: (end - start + 1) * unit, backgroundColor: row.color }}>
                {row.progress !== undefined && <span className="gantt-progress" style={{ width: row.progress + '%' }} />}
                {row.milestone && <span className="gantt-diamond">◆</span>}
                <span className="gantt-caption">{active ? iso(start) + ' – ' + iso(end) : row.title}</span>
                {editable && update && config.endField && <><i data-drag="start" /><i data-drag="end" /></>}
              </button>}
              {dates && drag?.id === row.id && drag.mode === 'new' && <div className="gantt-selection" style={{ left: position(dates.start), width: (dates.end - dates.start + 1) * unit }} />}
            </div>
          </div>;
        })}
        {editable && create && <div className="gantt-row"><div className="gantt-name"><small>{text('Drag to add', '드래그하여 추가')}</small></div>
          <div className="gantt-lane" onPointerDown={event => begin(event)}>
            {dates && drag?.id === '' && <div className="gantt-selection" style={{ left: position(dates.start), width: (dates.end - dates.start + 1) * unit }} />}
          </div></div>}
        {rows.some(row => row.links.length) && <svg className="gantt-links" width={width} height={rows.length * 54} aria-hidden="true">
          {rows.map((row, i) => row.valid && row.links.map(id => {
            const source = indices.get(id)!;
            const x = position(rows[source].end! + 1);
            const y = source * 54 + 27;
            const dest = position(row.start!);
            const top = i * 54 + 27;
            return <path key={row.id + id} d={`M${x} ${y}h6V${top - 21}H${dest - 6}V${top}h6m-4 -4l4 4 -4 4`} />;
          }))}
        </svg>}
      </div>
    </div>}
    {dates && <output>{iso(dates.start)} – {iso(dates.end)}</output>}
  </section>;
}
