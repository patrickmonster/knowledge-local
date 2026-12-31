import { useState, type CSSProperties } from 'react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useLanguage } from '../../i18n';
import { useRetrievalLanguage } from '../retrievalApi';
import { useWorkflowLanguage, type WorkflowEntry } from './Workflow';

const day = 86_400_000;
function dateOf(value: unknown) {
  if (typeof value !== 'string' || !value) return undefined;
  const time = Date.parse(value.slice(0, 10));
  return Number.isFinite(time) ? time : undefined;
}

export function TodoTimeline({ items, open, edit }: { edit: (item: WorkflowEntry) => React.ReactNode; items: WorkflowEntry[]; open: (id: string) => void }) {
  const { language, t } = useLanguage();
  const l = useRetrievalLanguage();
  const w = useWorkflowLanguage();
  const now = new Date();
  // 날짜 속성은 시각과 무관하다. 현지 날짜를 정수 단위로 계산해 일광 절약 시간의 영향을 피한다.
  const today = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
  const [offset, setOffset] = useState(0);
  const [days, setDays] = useState(14);
  const start = today - ((now.getDay() + 6) % 7) * day + offset * day;
  const end = start + (days - 1) * day;
  const format = (value: number) => new Date(value).toLocaleDateString(language, { year: 'numeric', month: 'short', day: 'numeric', timeZone: 'UTC' });
  const dates = Array.from({ length: days }, (_, index) => start + index * day);
  const scheduled = items.map(item => {
    const from = dateOf(item.metadata?.start_date);
    const to = dateOf(item.metadata?.due_date);
    return { item, from: from ?? to, to: to ?? from };
  }).sort((a, b) => (a.from ?? Infinity) - (b.from ?? Infinity));
  return <div className="todo-timeline">
    <div className="workflow-timeline-controls">
      <strong>{format(start)} – {format(end)}</strong>
      <select aria-label={l('표시 기간', 'Time scale')} value={days} onChange={event => setDays(Number(event.target.value))}>
        <option value={14}>{l('2주', '2 weeks')}</option><option value={28}>{l('4주', '4 weeks')}</option>
      </select>
      <button aria-label={l('이전 기간', 'Previous period')} onClick={() => setOffset(offset - days)}><ChevronLeft size={16} /></button>
      <button onClick={() => setOffset(0)}>{l('오늘', 'Today')}</button>
      <button aria-label={l('다음 기간', 'Next period')} onClick={() => setOffset(offset + days)}><ChevronRight size={16} /></button>
    </div>
    <div className="todo-scroll" key={start}>
      <div className="todo-calendar" style={{ '--days': days } as CSSProperties}>
        <div className="todo-calendar-head">
          <strong>{t('title')}</strong>
          {dates.map(value => {
            const date = new Date(value);
            return <span key={value} className={date.getUTCDay() % 6 === 0 ? 'weekend' : ''} aria-current={today === value ? 'date' : undefined}>
              {date.toLocaleDateString(language, { weekday: 'short', timeZone: 'UTC' })}<b>{date.getUTCDate()}</b>
            </span>;
          })}
        </div>
        {scheduled.map(({ item, from, to }) => {
          const left = Math.max(0, ((from ?? start) - start) / day);
          const right = Math.min(days, ((to ?? start) - start) / day + 1);
          const scheduled = from !== undefined && to !== undefined;
          const range = scheduled ? from === to ? format(from) : `${format(from)} – ${format(to)}` : w('unscheduled');
          return <div className="todo-linked-row" key={item.id}><button className="todo-calendar-row" onClick={() => open(item.id)} title={`${item.title} · ${range}`} data-status={item.status}>
            <strong><i />{item.title}</strong>
            <span className="todo-track">
              {today >= start && today <= end && <i style={{ left: `${((today - start) / day + .5) * 100 / days}%` }} />}
              {scheduled && right > left ? <span className="todo-bar" style={{ left: `${left * 100 / days}%`, width: `${(right - left) * 100 / days}%` }}>
                {item.title}
              </span> : <small>{scheduled && to < start && '← '}{range}{scheduled && from > end && ' →'}</small>}
            </span>
          </button>{edit(item)}</div>;
        })}
        {!scheduled.length && <p className="list-empty">{t('noEntries')}</p>}
      </div>
    </div>
  </div>;
}
