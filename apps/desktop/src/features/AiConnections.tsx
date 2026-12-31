import { useState } from 'react';
import { Bot, RefreshCw } from 'lucide-react';
import { dispatch, type AiId, type AiLimits, type AiStatus } from '../api';
import { ErrorText, Loading, useResource } from '../components/ui';
import { useLanguage } from '../i18n';

export const providers = {
  codex: 'Codex', claude: 'Claude Code', agy: 'Gemini · Antigravity', gemini: 'Gemini CLI',
};
export const usable = ({ state }: AiStatus) => state === 'aiReady' || state === 'aiUnknown';
export const readProviders = () => dispatch('ai_status', {});

function Quota({ provider }: { provider: AiId }) {
  const { t, date } = useLanguage();
  const [data, setData] = useState<AiLimits & { checked: string }>();
  const [loading, setLoading] = useState(false);
  const [failed, setFailed] = useState(false);
  const check = async () => {
    setLoading(true);
    setFailed(false);
    setData(undefined);
    try {
      const result = await dispatch('ai_limits', { provider });
      setData({ ...result, checked: new Date().toISOString() });
    } catch { setFailed(true); } finally { setLoading(false); }
  };
  if (provider === 'gemini') return <p>{t('aiNoLimits')}</p>;
  return <div className="ai-quota">
    <div className="button-row">
      {data && <small>{t('aiChecked')} · {date(data.checked)}</small>}
      <button className="button secondary compact" disabled={loading} onClick={() => void check()}>
        <RefreshCw size={13} className={loading ? 'spin' : ''} />{t('aiCheck')}
      </button>
    </div>
    {failed && <ErrorText error={t('aiLimitError')} />}
    {data && !data.windows.length && !data.report && <p>{t('aiNoLimits')}</p>}
    {data?.report && <pre>{data.report}</pre>}
    {data?.windows.map(({ label, minutes, remaining, reset, resetText }, index) => {
      const period = minutes === 10080 ? t('aiWeek') : minutes && minutes % 60 === 0 ? String(minutes / 60) + t('aiHour')
        : minutes ? String(minutes) + t('aiMin') : label?.replace('Current session', t('aiSession')).replace('Current week', t('aiWeek')).replace('all models', t('aiAll')) ?? t('aiSession');
      const time = reset ? date(new Date(reset * 1000).toISOString()) : resetText;
      return <div className="ai-window" key={index}>
        <div><span>{period}</span><strong>{Number(remaining.toFixed(1))}% {t('aiRemaining')}</strong></div>
        <progress aria-label={period} max={100} value={remaining} />
        {time && <small>{t('aiReset')} · {time}</small>}
      </div>;
    })}
  </div>;
}

export function AiConnections() {
  const { t } = useLanguage();
  const status = useResource(readProviders);
  return <section className="settings-card">
    <div className="ai-heading"><h2><Bot size={18} />{t('aiConnections')}</h2>
      <button className="text-button" onClick={status.refresh} disabled={status.loading}><RefreshCw size={14} />{t('refresh')}</button>
    </div>
    <p className="config-hint">{t('aiConnectionHint')}</p>
    {status.loading && <Loading />}
    <ErrorText error={status.error} onRetry={status.refresh} />
    {!status.loading && !status.error && status.value?.map((item) =>
      <div className="setting-row wrap ai-provider" key={item.id}>
        <div className="setting-row-text">
          <div className="button-row"><strong>{providers[item.id]}</strong>
            <span className={item.state === 'aiReady' ? 'chip ai-ready' : 'chip neutral'}>{t(item.state)}</span>
          </div>
          {usable(item) && <p>{t('aiFeatures')}</p>}
          <code>{item.id} {item.version}</code>
        </div>
        {usable(item) && <Quota provider={item.id} />}
      </div>)}
  </section>;
}
