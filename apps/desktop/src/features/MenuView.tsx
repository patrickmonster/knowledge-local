import { Schedule } from './Schedule';
import { useLayoutLabels } from './MenuViews';
import { iso, today } from './scheduleModel';
import { CalendarDays, ChartGantt, Check, Columns3, List, Route, Table2 } from 'lucide-react';
import type { KnowledgeDocument } from '../api';
import { useLanguage } from '../i18n';
import { scheduled, joinBody, menuLayouts, splitBody, type CustomMenu, type MenuField, type MenuLayout } from '../menus';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import './menuView.css';

type Item = Pick<KnowledgeDocument, 'id' | 'title' | 'body' | 'favorite'>;
type View = Pick<CustomMenu, 'fields' | 'layout' | 'layoutConfig'>;
const icons = { list: List, table: Table2, cards: Columns3, progress: Route, gantt: ChartGantt, calendar: CalendarDays };

export function LayoutPicker({ value, change }: { value: MenuLayout; change: (value: MenuLayout) => void }) {
  const text = useKnowledgeLanguage();
  const labels = useLayoutLabels();
  const hints = {
    gantt: text('Compare date ranges on a timeline.', '작업 기간을 가로 타임라인에서 비교해요.'),
    calendar: text('See one month at a time.', '일정을 월간 달력에 표시해요.'),
    list: text('Open documents from a compact list.', '목록에서 긴 문서를 하나씩 열어봐요.'),
    table: text('Compare the same fields across items.', '여러 항목의 값을 나란히 비교해요.'),
    cards: text('Scan a summary of each item.', '항목마다 주요 정보를 카드 한 장에 모아 봐요.'),
    progress: text('The first select field sets the stages in order.', '첫 번째 선택 필드의 선택지 순서대로 진행 상황을 표시해요.'),
  };
  return <div className="menu-layout">
    <div className="button-row" role="group" aria-label={text('Layout', '화면 구성')}>
      {menuLayouts.map(layout => {
        const Icon = icons[layout];
        return <button type="button" className="button secondary compact" key={layout} title={hints[layout]}
          aria-pressed={value === layout} onClick={() => change(layout)}><Icon size={15} />{labels[layout]}</button>;
      })}
    </div>
    <p className="config-hint">{hints[value]}</p>
  </div>;
}

function Stages({ field, value }: { field: MenuField; value: string }) {
  const text = useKnowledgeLanguage();
  const steps = field.options ?? [];
  const current = steps.indexOf(value);
  return <span className="menu-stages">
    {current < 0 && <span>{field.label ?? field.name} · {value || text('Not set', '미지정')}</span>}
    <span className="menu-track">
      {steps.map((step, index) => <span key={index} className={index < current ? 'past' : undefined}
        aria-current={index === current ? 'step' : undefined}>
        <span>{index < current ? <Check size={13} /> : index + 1}</span>{step}
      </span>)}
    </span>
  </span>;
}

export function MenuRows({ menu, items, open }: { menu: View; items: Item[]; open?: (id: string) => void }) {
  const { t } = useLanguage();
  const text = useKnowledgeLanguage();
  if (scheduled(menu.layout)) return <Schedule menu={menu} items={items} open={open} />;
  const rows = items.map(item => {
    const values = new Map(splitBody(item.body ?? '').properties);
    return { ...item, title: (item.favorite ? '★ ' : '') + item.title, get: (field: MenuField) => {
      const value = values.get(field.name) ?? '';
      if (field.type === 'checkbox' && value) return value === 'true' ? text('Yes', '예') : text('No', '아니요');
      return value;
    } };
  });
  if (!rows.length) return null;
  const primary = menu.fields[0];
  const combined = primary && rows.every((row, i) => row.get(primary) === items[i].title);
  const columns = combined ? menu.fields.slice(1) : menu.fields;
  if (menu.layout === 'table') return <div className="menu-table"><table>
    <thead><tr><th>{combined ? primary.label ?? primary.name : t('title')}</th>{columns.map((field, i) => <th key={i}>{field.label ?? field.name}</th>)}</tr></thead>
    <tbody>{rows.map(row => <tr key={row.id}>
      <th scope="row">{open ? <button className="text-button" onClick={() => open(row.id)}>{row.title}</button> : row.title}</th>
      {columns.map((field, i) => <td key={i}>{row.get(field) || '—'}</td>)}
    </tr>)}</tbody>
  </table></div>;
  const stage = menu.layout === 'progress' && menu.fields.find(field => field.type === 'select');
  return <div className={stage ? 'menu-progress' : 'menu-cards'}>
    {rows.map(row => {
      const content = <>
        <span className="menu-summary"><strong>{row.title}</strong>
          {columns.map((field, i) => field !== stage && <span key={i}>
            <span>{field.label ?? field.name}</span> {row.get(field) || '—'}
          </span>)}
        </span>
        {stage && <Stages field={stage} value={row.get(stage)} />}
      </>;
      return open ? <button className="menu-item" key={row.id} onClick={() => open(row.id)}>{content}</button>
        : <div className="menu-item" key={row.id}>{content}</div>;
    })}
  </div>;
}

// Preview rows use only the proposed schema. They are never saved as documents.
export function MenuPreview({ menu }: { menu: View }) {
  const text = useKnowledgeLanguage();
  if (!menu.layout || menu.layout === 'list') return null;
  const items = [0, 1].map(index => ({
    id: String(index), title: text('Sample item', '예시 항목') + ' ' + (index + 1),
    body: joinBody(menu.fields.map(field => {
      const sample = {
        barcode: '000' + (index + 1), select: field.options?.[index] ?? field.options?.[0] ?? '', text: text('Example', '예시'),
        date: iso(today() + index + (field === menu.fields.find(f => f.type === 'date') ? 0 : 3)), number: String((index + 1) * 10), checkbox: String(!index),
      };
      return [field.name, sample[field.type]];
    }), ''),
  }));
  return <div className="menu-preview" aria-label={text('Layout preview', '화면 미리보기')} role="group">
    <MenuRows menu={menu} items={items} />
  </div>;
}
