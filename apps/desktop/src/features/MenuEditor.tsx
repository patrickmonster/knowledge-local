import { useState, type FormEvent } from 'react';
import { Plus, Sparkles, Trash2 } from 'lucide-react';
import { errorMessage } from '../api';
import { ErrorText, Modal } from '../components/ui';
import { useLanguage } from '../i18n';
import { scheduleFields, ViewFields } from './MenuViews';
import { scheduleConfig } from './scheduleModel';
import { scheduled, selectDefault, viewConfigs, type MenuViews, fieldTypes, menuIcons, type CustomMenu, type FieldType } from '../menus';
import { LayoutPicker, MenuPreview } from './MenuView';
import { MenuGuide } from './MenuGuide';
import { customIcons } from '../navigation';

type FieldDraft = { key: string; savedName?: string; name: string; type: FieldType; options: string };

function editableFields(fields: CustomMenu['fields'], saved = false): FieldDraft[] {
  return fields.map(field => ({ key: crypto.randomUUID(), savedName: saved ? field.name : undefined,
    name: field.label ?? field.name, type: field.type, options: (field.options ?? []).join(', ') }));
}

export function MenuEditor({ menu, menus, onSave, onClose }: {
  menu?: CustomMenu; menus: CustomMenu[]; onSave: (menu: CustomMenu) => Promise<void>; onClose: () => void;
}) {
  const { t, language } = useLanguage();
  const [guiding, setGuiding] = useState(false);
  const guideTitle = language === 'ko' ? 'AI와 메뉴 만들기' : 'Design a menu with AI';
  const [name, setName] = useState(menu?.name ?? '');
  const [icon, setIcon] = useState(menu?.icon ?? 'folder');
  const [template, setTemplate] = useState(menu?.template ?? '');
  const [fields, setFields] = useState(() => editableFields(menu?.fields ?? [], true));
  const [tool, setTool] = useState(menu?.tool);
  const [html, setHtml] = useState(menu?.html ?? '');
  const [layout, setLayout] = useState(menu?.layout ?? 'list');
  const [views, setViews] = useState<MenuViews>(() => menu ? viewConfigs(menu) : {});
  const config = views[layout] ?? {};
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const change = (key: string, patch: Partial<FieldDraft>) =>
    setFields((previous) => previous.map((field) => field.key === key ? { ...field, ...patch } : field));

  const definitions = fields.map(field => ({
    name: field.savedName ?? field.name.trim(), type: field.type,
    ...(field.savedName && field.savedName !== field.name.trim() && { label: field.name.trim() }),
    ...(field.type === 'select' && { options: field.options.split(',').map(option => option.trim()).filter(Boolean) }),
  }));
  const stage = definitions.find(field => field.type === 'select');
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (pending || !name.trim()) return;
    const saved: CustomMenu = {
      id: menu?.id ?? crypto.randomUUID().slice(0, 8), name: name.trim(), icon, template, html, fields: definitions,
      ...selectDefault({ ...views, [layout]: scheduled(layout) ? scheduleConfig(definitions, config) : config }, layout), tool: tool ?? null,
    };
    if (tool && (layout === 'list' || !definitions.length)) {
      return setError(language === 'ko' ? '도구를 사용하려면 표, 카드, 단계형 중 하나와 필드가 필요해요.' : 'Choose a table, cards or progress layout and at least one field to use this tool.');
    }
    if (layout === 'progress' && (!stage?.options?.length || new Set(stage.options).size !== stage.options.length)) {
      return setError(language === 'ko' ? '단계형 화면에는 중복 없는 단계가 담긴 선택 필드가 필요합니다.' : 'Progress needs a select field with unique stages.');
    }
    const names = saved.fields.map(field => field.name);
    const labels = saved.fields.map(field => field.label ?? field.name);
    if (menus.some((item) => item.id !== saved.id && item.name === saved.name)) return setError(t('menuNameTaken'));
    if (labels.some(value => !value || value.includes(':')) || new Set(labels).size !== labels.length ||
      new Set(names).size !== names.length) return setError(t('menuFieldInvalid'));
    if (saved.fields.some((field) => field.type === 'select' && !field.options?.length)) return setError(t('menuOptionsRequired'));
    setPending(true);
    setError('');
    try { await onSave(saved); } catch (reason) { setError(errorMessage(reason)); setPending(false); }
  };

  if (guiding) return <Modal title={guideTitle} onClose={() => setGuiding(false)} className="wide-modal">
    <MenuGuide back={() => setGuiding(false)} replacing={Boolean(name || html || template || fields.length || icon !== 'folder' || layout !== 'list')}
      apply={draft => {
        setTool(draft.tool);
        setHtml(draft.html ?? '');
        setViews(viewConfigs(draft));
        setLayout(draft.layout ?? 'list');
        setName(draft.name);
        setIcon(draft.icon);
        setTemplate(draft.template);
        setFields(editableFields(draft.fields));
        setError('');
        setGuiding(false);
      }} />
  </Modal>;

  return <Modal title={t(menu ? 'menuEdit' : 'menuAdd')} onClose={() => { if (!pending) onClose(); }} className="wide-modal">
    {!menu && <button type="button" className="button secondary" disabled={pending} onClick={() => setGuiding(true)}>
      <Sparkles size={15} />{guideTitle}
    </button>}
    <form onSubmit={(event) => void submit(event)}>
      <label className="field"><span>{t('menuName')}</span><input value={name} maxLength={40} autoFocus onChange={(event) => setName(event.target.value)} /></label>
      <LayoutPicker value={layout} change={next => {
        setLayout(next);
        const extra = scheduleFields(definitions, next, language === 'ko');
        if (extra.length) setFields(previous => [...previous, ...editableFields(extra)]);
        if (next === 'progress' && !stage) {
          setFields(previous => [...previous, ...(previous.length ? [] : [{
            key: crypto.randomUUID(), name: language === 'ko' ? '항목명' : 'Item', type: 'text' as const, options: '',
          }]), { key: crypto.randomUUID(), name: language === 'ko' ? '진행 단계' : 'Stage',
            type: 'select', options: language === 'ko' ? '대기, 진행 중, 완료' : 'Pending, In progress, Done' }]);
        }
      }} />
      {scheduled(layout) && <ViewFields layout={layout} fields={definitions} config={config}
        change={next => setViews({ ...views, [layout]: next })} />}
      {layout !== 'list' && <MenuPreview menu={{ layout, fields: definitions, layoutConfig: config }} />}
      <div className="field"><span>{t('menuIcon')}</span><div className="icon-picker" role="group" aria-label={t('menuIcon')}>
        {menuIcons.map((item) => {
          const Icon = customIcons[item];
          return <button type="button" className="icon-button" key={item} aria-label={item} aria-pressed={icon === item} onClick={() => setIcon(item)}><Icon size={16} /></button>;
        })}
      </div></div>
      <div className="field"><span>{t('menuFields')}</span>
        {fields.map((field, index) => <div className="menu-field-row" key={field.key}>
          <input value={field.name} aria-label={`${t('menuFieldName')} ${index + 1}`} placeholder={t('menuFieldName')} onChange={(event) => change(field.key, { name: event.target.value })} />
          <select value={field.type} aria-label={`${t('kind')} ${index + 1}`} onChange={(event) => change(field.key, { type: event.target.value as FieldType })}>
            {fieldTypes.map((type) => <option value={type} key={type}>{t(`field_${type}`)}</option>)}
          </select>
          {field.type === 'select' && <input value={field.options} aria-label={`${t('menuOptions')} ${index + 1}`} placeholder={t('menuOptions')} onChange={(event) => change(field.key, { options: event.target.value })} />}
          <button type="button" className="icon-button" aria-label={`${t('delete')} ${index + 1}`} title={t('delete')} onClick={() => setFields((previous) => previous.filter((item) => item.key !== field.key))}><Trash2 size={15} /></button>
        </div>)}
        <button type="button" className="text-button" onClick={() => setFields((previous) => [...previous, { key: crypto.randomUUID(), name: '', type: 'text', options: '' }])}><Plus size={15} />{t('menuFieldAdd')}</button>
      </div>
      {tool && <div className="menu-action">
        <strong>{tool.label}</strong><small>{tool.packages.join(' · ')}</small>
        <button type="button" className="text-button" onClick={() => setTool(undefined)}>{language === 'ko' ? '도구 제거' : 'Remove tool'}</button>
      </div>}
      {layout !== 'list' && <details>
        <summary>{language === 'ko' ? '입력 화면 HTML · 고급' : 'Input HTML · Advanced'}</summary>
        <label className="field"><span>{language === 'ko' ? '필드 배치' : 'Field layout'}</span>
          <textarea rows={4} maxLength={20000} placeholder={`<section><menu-field name="${definitions[0]?.name || '…'}"></menu-field></section>`}
            value={html} onChange={event => setHtml(event.target.value)} /></label>
        {definitions.map(field => field.label && <small key={field.name}>{field.label} → {field.name}</small>)}
      </details>}
      <label className="field"><span>{t('menuTemplate')}</span><textarea value={template} rows={5} placeholder={t('bodyPlaceholder')} onChange={(event) => setTemplate(event.target.value)} /></label>
      <ErrorText error={error} />
      <div className="modal-actions"><button type="button" className="button secondary" disabled={pending} onClick={onClose}>{t('cancel')}</button>
        <button className="button primary" disabled={pending || !name.trim()}>{t(pending ? 'saving' : 'save')}</button></div>
    </form>
  </Modal>;
}
