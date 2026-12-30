import { useCallback, useState, type FormEvent } from 'react';
import { KeyRound, Trash2 } from 'lucide-react';
import { dispatch, errorMessage, type Approval } from '../api';
import { ErrorText, Modal, useActions, useResource } from '../components/ui';
import { useLanguage } from '../i18n';

export function OAuthSettings() {
  const { t } = useLanguage();
  const { confirm, notice } = useActions();
  const read = useCallback(() => dispatch('get_oauth', {}), []);
  const oauth = useResource(read);
  const [publicUrl, setPublicUrl] = useState<string>();
  const [name, setName] = useState('Gemini');
  const [redirect, setRedirect] = useState('');
  const [issued, setIssued] = useState<{ client_id: string; client_secret: string }>();
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const run = async (operation: () => Promise<void>) => {
    if (pending) return;
    setPending(true);
    setError('');
    try { await operation(); } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };
  const saveUrl = (event: FormEvent) => {
    event.preventDefault();
    void run(async () => {
      oauth.setValue(await dispatch('set_public_url', { public_url: publicUrl ?? '' }));
      setPublicUrl(undefined);
      notice(t('saved'));
    });
  };
  const create = (event: FormEvent) => {
    event.preventDefault();
    void run(async () => {
      setIssued(await dispatch('create_oauth_client', { name, redirect_uri: redirect }));
      setRedirect('');
      oauth.refresh();
    });
  };
  const remove = async (id: string, label: string) => {
    if (!await confirm({ title: t('oauthDelete'), description: label, action: t('delete'), danger: true })) return;
    await run(async () => {
      oauth.setValue(await dispatch('delete_oauth_client', { id }));
      setIssued(undefined);
    });
  };
  const value = oauth.value;
  return <section className="settings-card">
    <h2><KeyRound size={18} />{t('oauthTitle')}</h2>
    <p className="config-hint">{t('oauthHint')}</p>
    <ErrorText error={oauth.error || error} onRetry={oauth.error ? oauth.refresh : undefined} />
    {value && <>
      <form className="inline-form" onSubmit={saveUrl}>
        <label className="field"><span>{t('oauthPublicUrl')}</span><input value={publicUrl ?? value.public_url} placeholder="https://example.trycloudflare.com" onChange={(event) => setPublicUrl(event.target.value)} /></label>
        <button className="button secondary" disabled={pending || publicUrl === undefined}>{t('save')}</button>
      </form>
      <div className="setting-row wrap"><span>{t('oauthServerUrl')}</span><code>{value.url}</code></div>
      <form onSubmit={create}>
        <label className="field"><span>{t('oauthAppName')}</span><input value={name} onChange={(event) => setName(event.target.value)} /></label>
        <label className="field"><span>{t('oauthRedirect')}</span><input value={redirect} onChange={(event) => setRedirect(event.target.value)} /></label>
        <button className="button primary" disabled={pending || !name.trim() || !redirect.trim()}>{t('oauthCreate')}</button>
      </form>
      {issued && <div className="properties" role="status">
        <div><dt>{t('oauthClientId')}</dt><dd><code>{issued.client_id}</code></dd></div>
        <div><dt>{t('oauthSecret')}</dt><dd><code>{issued.client_secret}</code></dd></div>
        <p>{t('oauthOnce')}</p>
      </div>}
      {value.clients.map((client) => <div className="setting-row" key={client.id}>
        <span><strong>{client.name}</strong><br /><small className="muted">{client.id} · {client.redirect_uri}</small></span>
        <button className="icon-button" aria-label={`${t('delete')} ${client.name}`} title={t('delete')} onClick={() => void remove(client.id, client.name)}><Trash2 size={15} /></button>
      </div>)}
    </>}
  </section>;
}

export function ApprovalDialog({ request, onDone }: { request: Approval; onDone: () => void }) {
  const { t } = useLanguage();
  const [error, setError] = useState('');
  const decide = async (approve: boolean) => {
    try {
      await dispatch('decide_oauth', { id: request.id, approve });
      onDone();
    } catch (reason) { setError(errorMessage(reason)); }
  };
  return <Modal title={t('oauthRequest')} onClose={() => void decide(false)}>
    <p>{t('oauthRequestHint')}</p>
    <div className="setting-row"><span>{t('oauthAppName')}</span><strong>{request.name}</strong></div>
    <div className="setting-row wrap"><span>{t('oauthRedirect')}</span><code>{request.redirect_uri}</code></div>
    <p className="approval-code">{request.code}</p>
    <ErrorText error={error} />
    <div className="modal-actions"><button className="button secondary" onClick={() => void decide(false)}>{t('oauthDeny')}</button>
      <button className="button primary" onClick={() => void decide(true)}>{t('oauthApprove')}</button></div>
  </Modal>;
}
