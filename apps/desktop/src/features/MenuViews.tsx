import { useState } from 'react';
import { Plus, Settings2, Star } from 'lucide-react';
import { errorMessage } from '../api';
import { ErrorText, Modal } from '../components/ui';
import { useLanguage } from '../i18n';
import { menuLayouts, scheduled, selectDefault, viewConfigs, type Binding, type CustomMenu, type LayoutConfig, type MenuField, type MenuLayout, type Zoom } from '../menus';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import { scheduleConfig, statusColor } from './scheduleModel';

export function useLayoutLabels() {
  const text = useKnowledgeLanguage();
  return {
    list: text('List', '목록'), table: text('Table', '표'), cards: text('Cards', '카드'), progress: text('Progress', '단계형'),
    gantt: text('Gantt', '간트 차트'), calendar: text('Calendar', '달력'),
  };
}

export function ZoomSelect({ value, change }: { value: Zoom; change: (value: Zoom) => void }) {
  const text = useKnowledgeLanguage();
  return <select value={value} aria-label={text('Time scale', '시간 단위')} onChange={e => change(e.target.value as Zoom)}>
    <option value="day">{text('Day', '일')}</option><option value="week">{text('Week', '주')}</option><option value="month">{text('Month', '월')}</option>
  </select>;
}

export function ViewFields({ layout, fields, config, change, statuses = [] }: {
  layout: MenuLayout; fields: MenuField[]; config: LayoutConfig; change: (value: LayoutConfig) => void; statuses?: string[];
}) {
  const text = useKnowledgeLanguage();
  const mapped = scheduleConfig(fields, config);
  const field = (key: Binding, label: string, fallback = '') => <label className="field" key={key}><span>{label}</span>
    <select value={mapped[key] ?? ''} onChange={event => change({ ...config, [key]: event.target.value })}>
      {key !== 'startField' && <option value="">{fallback || '—'}</option>}
      {fields.map((f, i) => f.name && <option key={i} value={f.name}>{f.label ?? f.name}</option>)}
    </select>
  </label>;
  const options = fields.find(f => f.name === mapped.statusField)?.options;
  const values = new Set([...(options ?? []), ...statuses, ...Object.keys(config.colors ?? {})]);
  const [custom, setCustom] = useState('');
  return <div className="view-settings">
    {scheduled(layout) && <>
      <div className="view-fields">
        {field('titleField', text('Title field', '제목 필드'), text('Document title', '문서 제목'))}
        {field('subtitleField', text('Subtitle', '부제목'))}
        {field('startField', text('Start date', '시작일'))}
        {field('endField', text('End date', '종료일'), text('Single day', '하루 일정'))}
        {field('statusField', text('Status field', '상태 필드'))}
        {field('assigneeField', text('Assignee', '담당자'))}
      </div>
      <div className="button-row">
        {layout === 'gantt' && <ZoomSelect value={config.defaultZoom ?? 'day'} change={defaultZoom => change({ ...config, defaultZoom })} />}
        <label><input type="checkbox" checked={config.editable !== false} onChange={e => change({ ...config, editable: e.target.checked })} /> {text('Allow schedule edits', '일정 편집 허용')}</label>
      </div>
      {mapped.statusField && <div className="view-colors">
        <strong>{text('Status colors', '상태별 색상')}</strong>
        {[...values].map(status => <label key={status}><input type="color" value={statusColor(status, config.colors)}
          onChange={e => change({ ...config, colors: { ...config.colors, [status]: e.target.value } })} />{status}</label>)}
        {!options && <><input value={custom} placeholder={text('Status', '상태 이름')} onChange={e => setCustom(e.target.value)} />
          <button type="button" className="text-button" disabled={!custom.trim()} onClick={() => {
            change({ ...config, colors: { ...config.colors, [custom.trim()]: statusColor(custom.trim(), config.colors) } }); setCustom('');
          }}>{text('Add color', '색상 추가')}</button></>}
      </div>}
      <details><summary>{text('Project fields', '프로젝트 관리 필드')}</summary>
        <p className="config-hint">{text('Use document IDs or task titles for parent and predecessors (comma separated). Link to-dos and task history by ID.',
          '상위 작업과 선행 작업에는 문서 ID 또는 작업명을 입력하세요. 선행 작업은 쉼표로 구분하고, 할 일과 작업 이력은 ID로 연결합니다.')}</p>
        <div className="view-fields">
          {field('progressField', text('Progress (%)', '진행률 (%)'))}{field('milestoneField', text('Milestone', '마일스톤'))}
          {field('parentField', text('Parent', '상위 작업'))}{field('dependencyField', text('Predecessors', '선행 작업'))}
          {field('todoField', text('To-do ID', '할 일 ID'))}{field('taskField', text('Task ID', '작업 이력 ID'))}
        </div>
      </details>
    </>}
    <div className="view-fields">
      {field('filterField', text('Filter by', '필터 필드'))}
      {config.filterField && <label className="field"><span>{text('Contains', '포함하는 값')}</span><input value={config.filterValue ?? ''}
        onChange={e => change({ ...config, filterValue: e.target.value })} /></label>}
      {field('sortField', text('Sort by', '정렬 기준'))}
      {config.sortField && <label><input type="checkbox" checked={!!config.descending} onChange={e => change({ ...config, descending: e.target.checked })} /> {text('Descending', '내림차순')}</label>}
      {field('groupField', text('Group by', '그룹 기준'))}
    </div>
  </div>;
}

export function scheduleFields(fields: MenuField[], layout: MenuLayout, ko: boolean) {
  if (!scheduled(layout) || scheduleConfig(fields).startField) return [];
  const extra: MenuField[] = [];
  if (!fields.length) extra.push({ name: ko ? '작업명' : 'Title', type: 'text' });
  extra.push({ name: ko ? '시작일' : 'Start', type: 'date' });
  if (layout === 'gantt' && !scheduleConfig(fields).endField) extra.push({ name: ko ? '종료일' : 'End', type: 'date' });
  if (!fields.length) extra.push({ name: ko ? '상태' : 'Status', type: 'select', options: ko ? ['대기', '진행 중', '완료', '취소'] : ['Pending', 'In progress', 'Done', 'Cancelled'] });
  return extra;
}

export function ViewTabs({ menu, active, select, save, statuses }: {
  menu: CustomMenu; active: MenuLayout; select: (layout: MenuLayout) => void; save: (menu: CustomMenu) => Promise<void>; statuses: string[];
}) {
  const { t, language } = useLanguage();
  const text = useKnowledgeLanguage();
  const labels = useLayoutLabels();
  const views = viewConfigs(menu);
  const base = menu.layout ?? 'list';
  const available = menuLayouts.filter(layout => !views[layout] && (layout !== 'progress' || menu.fields.some(f => f.type === 'select')));
  const [edit, setEdit] = useState<MenuLayout>();
  const [config, setConfig] = useState<LayoutConfig>({});
  const [primary, setPrimary] = useState(false);
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const begin = (layout: MenuLayout) => {
    setEdit(layout); setConfig(views[layout] ?? {}); setPrimary(base === layout); setError('');
  };
  const extra = edit ? scheduleFields(menu.fields, edit, language === 'ko') : [];
  const fields = [...menu.fields, ...extra];
  const commit = async (remove = false) => {
    if (!edit || pending) return;
    if (remove) delete views[edit];
    else views[edit] = scheduled(edit) ? scheduleConfig(fields, config) : config;
    setPending(true);
    try {
      await save({ ...menu, fields, ...selectDefault(views, primary && !remove ? edit : base) });
      select(remove ? base : edit);
      setEdit(undefined);
    } catch (reason) { setError(errorMessage(reason)); }
    finally { setPending(false); }
  };
  const settings = text('View settings', '보기 설정');
  const add = text('Add view', '보기 추가');
  return <div className="view-tabs">
    {(Object.keys(views) as MenuLayout[]).map(layout => <button key={layout} aria-pressed={layout === active}
      onClick={() => select(layout)}>{layout === base && <Star size={12} fill="currentColor" aria-label={text('Default', '기본 보기')} />}{labels[layout]}</button>)}
    {!!available.length && <button onClick={() => begin(available[0])}><Plus size={14} />{add}</button>}
    <button aria-label={settings} title={settings} onClick={() => begin(active)}><Settings2 size={15} /></button>
    {edit && <Modal title={views[edit] ? settings : add} className="wide-modal" onClose={() => { if (!pending) setEdit(undefined); }}>
      {views[edit] ? <h3>{labels[edit]}</h3> : <div className="button-row view-select">{available.map(layout =>
        <button className="button secondary compact" key={layout} aria-pressed={layout === edit} onClick={() => begin(layout)}>{labels[layout]}</button>)}</div>}
      {extra.length > 0 && <p className="config-hint">{text('New fields', '추가될 필드')} · {extra.map(f => f.name).join(', ')}</p>}
      <ViewFields fields={fields} layout={edit} config={config} change={setConfig} statuses={statuses} />
      <label><input type="checkbox" checked={primary} disabled={edit === base || (edit === 'list' && !!menu.tool)}
        onChange={e => setPrimary(e.target.checked)} /> {text('Default view', '기본 보기로 지정')}</label>
      <ErrorText error={error} />
      <div className="modal-actions">
        {views[edit] && edit !== base && <button className="text-button" disabled={pending} onClick={() => void commit(true)}>{text('Remove view', '보기 삭제')}</button>}
        <button className="button secondary" disabled={pending} onClick={() => setEdit(undefined)}>{t('cancel')}</button>
        <button className="button primary" disabled={pending} onClick={() => void commit()}>{t('save')}</button>
      </div>
    </Modal>}
  </div>;
}
