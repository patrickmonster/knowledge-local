import { useEffect, useRef, useState } from 'react';
import { ArrowRight, RefreshCw } from 'lucide-react';
import { dispatch, type AiId, type AiLimits } from '../api';
import { useLanguage } from '../i18n';
import { providers } from './AiConnections';
import './chatUsage.css';

export function ChatUsage({ provider, settings }: { provider: AiId; settings: () => void }) {
  return <Usage key={provider} provider={provider} settings={settings} />;
}

function Usage({ provider, settings }: { provider: AiId; settings: () => void }) {
  const { t, language } = useLanguage();
  const ko = language === 'ko';
  const [limits, setLimits] = useState<AiLimits>();
  const [loading, setLoading] = useState(false);
  const [failed, setFailed] = useState(false);
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const label = ko ? '플랜 사용량 한도' : 'Plan usage limits';
  const check = async () => {
    if (loading) return;
    setLoading(true);
    setFailed(false);
    try { setLimits(await dispatch('ai_limits', { provider })); }
    catch { setFailed(true); setLimits(undefined); }
    finally { setLoading(false); }
  };
  useEffect(() => {
    if (!open) return;
    const position = () => {
      const anchor = button.current?.getBoundingClientRect();
      if (!anchor || !panel.current) return;
      const style = panel.current.style;
      style.left = Math.max(12, Math.min(anchor.left, window.innerWidth - panel.current.offsetWidth - 12)) + 'px';
      style.bottom = window.innerHeight - anchor.top + 8 + 'px';
      style.maxHeight = Math.max(100, anchor.top - 20) + 'px';
    };
    position();
    window.addEventListener('resize', position);
    window.addEventListener('scroll', position, true);
    return () => {
      window.removeEventListener('resize', position);
      window.removeEventListener('scroll', position, true);
    };
  }, [open]);
  const first = limits?.windows[0];
  return <>
    <button type="button" className="icon-button chat-usage-button" title={label} aria-label={label} aria-expanded={open}
      ref={button} onClick={() => {
        if (open) panel.current?.hidePopover();
        else { panel.current?.showPopover(); setOpen(true); void check(); }
      }}>
      <svg width="19" height="19" viewBox="0 0 20 20" aria-hidden="true" className={loading ? 'spin' : ''}>
        <circle cx="10" cy="10" r="7.5" stroke="var(--border)" strokeWidth="2.4" fill="none" />
        <circle cx="10" cy="10" r="7.5" pathLength="100" strokeDasharray={first ? (100 - first.remaining) + ' 100' : '24 100'}
          transform="rotate(-90 10 10)" stroke="var(--accent)" strokeWidth="2.4" fill="none" />
      </svg>
    </button>
    <div ref={panel} className="chat-usage-popup" popover="auto" onToggle={e => setOpen(e.currentTarget.matches(':popover-open'))}
      role="dialog" aria-label={label} aria-busy={loading}>
      <header><span>{label} · {limits?.plan || providers[provider]}</span>
        <button type="button" className="text-button" onClick={() => { panel.current?.hidePopover(); settings(); }}>
          {ko ? '모두 보기' : 'View all'} <ArrowRight size={14} />
        </button>
      </header>
      {loading && !limits && <RefreshCw className="spin" size={15} />}
      {failed && <p role="alert">{t('aiLimitError')} <button type="button" className="text-button" onClick={check}>{t('refresh')}</button></p>}
      {limits && !limits.windows.length && !limits.report && <p>{t('aiNoLimits')}</p>}
      {limits?.report && <pre>{limits.report}</pre>}
      {limits?.windows.map(({ remaining, minutes, label, reset, resetText }, index) => {
        const period = minutes === 10080 ? t('aiWeek') : minutes && minutes % 60 === 0 ? String(minutes / 60) + t('aiHour') + (ko ? ' 제한' : ' limit')
          : minutes ? String(minutes) + t('aiMin') : label?.replace('Current session', t('aiSession')).replace('Current week', t('aiWeek')).replace('all models', t('aiAll')) ?? t('aiSession');
        const time = reset ? new Intl.DateTimeFormat(language, { weekday: 'short', hour: 'numeric', minute: '2-digit' }).format(reset * 1000) : resetText;
        const used = Number((100 - remaining).toFixed(1));
        return <div className="chat-usage-window" key={index}>
          <div><strong>{period}</strong><span>{time && (ko ? time + '에 초기화' : 'Resets ' + time)}</span><span>{used}%</span></div>
          <progress max={100} value={used} aria-label={period + (ko ? ' 사용량' : ' used')} />
        </div>;
      })}
    </div>
  </>;
}
