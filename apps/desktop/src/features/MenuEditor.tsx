import { useState, type FormEvent } from 'react';
import { Plus, Trash2 } from 'lucide-react';
import { errorMessage } from '../api';
import { ErrorText, Modal } from '../components/ui';
import { useLanguage } from '../i18n';
import { fieldTypes, menuIcons, type CustomMenu, type FieldType } from '../menus';
import { customIcons } from '../navigation';

type FieldDraft = { key: string; name: string; type: FieldType; options: string };

export function MenuEditor({ menu, menus, onSave, onClose }: {
  menu?: CustomMenu; menus: CustomMenu[]; onSave: (menu: CustomMenu) => Promise<void>; onClose: () => void;
}) {
  const { t } = useLanguage();
  const [name, setName] = useState(menu?.name ?? '');
  const [icon, setIcon] = useState(menu?.icon ?? 'folder');
  const [template, setTemplate] = useState(menu?.template ?? '');
  const [fields, setFields] = useState<FieldDraft[]>(() => (menu?.fields ?? []).map((field) =>
    ({ key: crypto.randomUUID(), name: field.name, type: field.type, options: (field.options ?? []).join(', ') })));
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const change = (key: string, patch: Partial<FieldDraft>) =>
    setFields((previous) => previous.map((field) => field.key === key ? { ...field, ...patch } : field));

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (pending || !name.trim()) return;
    const saved: CustomMenu = {
      id: menu?.id ?? crypto.randomUUID().slice(0, 8), name: name.trim(), icon, template,
      fields: fields.map((field) => ({
        name: field.name.trim(), type: field.type,
        ...(field.type === 'select' && { options: field.options.split(',').map((option) => option.trim()).filter(Boolean) }),
      })),
    };
    const names = saved.fields.map((field) => field.name);
    if (menus.some((item) => item.id !== saved.id && item.name === saved.name)) return setError(t('menuNameTaken'));
    if (names.some((value) => !value || value.includes(':')) || new Set(names).size !== names.length) return setError(t('menuFieldInvalid'));
    if (saved.fields.some((field) => field.type === 'select' && !field.options?.length)) return setError(t('menuOptionsRequired'));
    setPending(true);
    setError('');
    try { await onSave(saved); } catch (reason) { setError(errorMessage(reason)); setPending(false); }
  };

  return <Modal title={t(menu ? 'menuEdit' : 'menuAdd')} onClose={() => { if (!pending) onClose(); }} className="wide-modal">
    <form onSubmit={(event) => void submit(event)}>
      <label className="field"><span>{t('menuName')}</span><input value={name} maxLength={40} autoFocus onChange={(event) => setName(event.target.value)} /></label>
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
      <label className="field"><span>{t('menuTemplate')}</span><textarea value={template} rows={5} placeholder={t('bodyPlaceholder')} onChange={(event) => setTemplate(event.target.value)} /></label>
      <ErrorText error={error} />
      <div className="modal-actions"><button type="button" className="button secondary" disabled={pending} onClick={onClose}>{t('cancel')}</button>
        <button className="button primary" disabled={pending || !name.trim()}>{t(pending ? 'saving' : 'save')}</button></div>
    </form>
  </Modal>;
}
