import { useState, type FormEvent } from 'react';
import { errorMessage, type Project } from '../api';
import { ErrorText, Modal } from '../components/ui';
import { useLanguage } from '../i18n';

export function ProjectName({ project, onSave, onClose }: { project: Project; onSave: (name: string) => Promise<void>; onClose: () => void }) {
  const { t } = useLanguage();
  const [name, setName] = useState(project.name);
  const [error, setError] = useState('');
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (name.trim()) void onSave(name.trim()).catch((reason) => setError(errorMessage(reason)));
  };
  return <Modal title={t('projectRename')} onClose={onClose}>
    <form onSubmit={submit}>
      <label className="field"><span>{t('projectName')}</span><input value={name} autoFocus onChange={(event) => setName(event.target.value)} /></label>
      <ErrorText error={error} />
      <div className="modal-actions"><button type="button" className="button secondary" onClick={onClose}>{t('cancel')}</button>
        <button className="button primary" disabled={!name.trim()}>{t('save')}</button></div>
    </form>
  </Modal>;
}
