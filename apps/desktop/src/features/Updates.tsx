import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowDownToLine, RefreshCw } from 'lucide-react';
import { dispatch } from '../api';
import { useActions } from '../components/ui';
import { useLanguage } from '../i18n';

const preference = 'knowledge.autoUpdate';
const interval = 6 * 60 * 60 * 1000;

export function useUpdates() {
  const [app, setApp] = useState<{ version: string; installed: boolean }>();
  const [automatic, setAutomatic] = useState(() => {
    try { return localStorage.getItem(preference) !== 'off'; } catch { return false; }
  });
  const [available, setAvailable] = useState<string | null>();
  const [phase, setPhase] = useState<'idle' | 'checking' | 'installing' | 'checkFailed' | 'installFailed'>('idle');
  const active = useRef(false);
  useEffect(() => {
    let mounted = true;
    void dispatch('app_version', {}).then((info) => { if (mounted) setApp(info); }).catch(() => {});
    return () => { mounted = false; };
  }, []);

  const check = useCallback(async () => {
    if (active.current) return;
    active.current = true;
    setPhase('checking');
    try {
      setAvailable(await dispatch('check_update', {}));
      setPhase('idle');
    } catch {
      setPhase('checkFailed');
    } finally { active.current = false; }
  }, []);
  useEffect(() => {
    if (!automatic || !app?.installed) return;
    void check();
    const timer = window.setInterval(() => void check(), interval);
    return () => window.clearInterval(timer);
  }, [automatic, app, check]);

  const install = async (version: string) => {
    if (active.current) return;
    active.current = true;
    setPhase('installing');
    try {
      await dispatch('install_update', { version });
    } catch {
      active.current = false;
      setPhase('installFailed');
    }
  };
  const toggle = (enabled: boolean) => {
    localStorage.setItem(preference, enabled ? 'on' : 'off');
    setAutomatic(enabled);
  };
  return { app, automatic, toggle, available, phase, check, install };
}

export function Updates({ state, disabled }: { state: ReturnType<typeof useUpdates>; disabled: boolean }) {
  const { t } = useLanguage();
  const { confirm } = useActions();
  const { app, automatic, toggle, available, phase, check, install } = state;
  if (!app) return null;
  const busy = disabled || phase === 'checking' || phase === 'installing';
  const approve = async () => {
    if (available && await confirm({
      title: `${t('installUpdate')} · v${available}`, description: t('updateWarning'), action: t('installUpdate'),
    })) await install(available);
  };
  return <section className="settings-card">
    <h2><ArrowDownToLine size={18} />{t('appUpdates')} · v{app.version}</h2>
    {app.installed ? <>
      <div className="setting-row">
        <div className="setting-row-text"><span>{t('autoCheck')}</span><small>{t('checkFrequency')}</small></div>
        <input type="checkbox" role="switch" className="switch" aria-label={t('autoCheck')} checked={automatic}
          onChange={(event) => toggle(event.target.checked)} />
      </div>
      <div className="setting-row wrap">
        <span role="status">{phase === 'checking' ? t('checkingUpdate') : available ? `${t('updateAvailable')} · v${available}`
          : phase === 'idle' && available === null ? t('upToDate') : ''}</span>
        <button className="button secondary" disabled={busy} onClick={() => void check()}><RefreshCw size={15} />{t('checkUpdate')}</button>
        {available && <button className="button primary" disabled={busy} onClick={() => void approve()}>{t('installUpdate')}</button>}
      </div>
      {(phase === 'checkFailed' || phase === 'installFailed') && <p role="alert">{t(phase)}</p>}
    </> : <p className="muted">{t('installedOnly')}</p>}
  </section>;
}

// 설치 중 다른 화면에서 새 편집을 시작하지 않도록 한다.
export function UpdateProgress() {
  const dialog = useRef<HTMLDialogElement>(null);
  const { t } = useLanguage();
  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);
  return <dialog className="modal" ref={dialog} aria-label={t('appUpdates')} onCancel={(event) => event.preventDefault()}>
    <div className="modal-body"><p role="status">{t('installingUpdate')}</p><progress /></div>
  </dialog>;
}
