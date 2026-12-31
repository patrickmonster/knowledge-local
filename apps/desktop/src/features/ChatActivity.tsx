import { Check, ChevronRight, CircleAlert, LoaderCircle, Terminal } from 'lucide-react';
import { useState } from 'react';
import { dispatch, type AiActivity } from '../api';
import { toolLabel } from './chatTools';
import { useLanguage } from '../i18n';

export function ChatActivity({ items, request }: { items?: AiActivity[]; request?: string }) {
  const { language } = useLanguage();
  if (!items?.length) return null;
  const ko = language === 'ko';
  const reasons = {
    name: ko ? '이름 일치' : 'Name match', trigger: ko ? '호출 문구 일치' : 'Trigger match',
    topic: ko ? '주제 일치' : 'Topic match', model: ko ? 'AI 요청' : 'Requested by AI', context: '',
  };
  const running = items.find(step => step.status === 'running');
  const waiting = request ? items.find(step => step.status === 'confirm') : undefined;
  const complete = items.every(item => item.status === 'done');
  const skills = [...new Set(items.flatMap(step => step.tool === 'get_skill' ? step.titles ?? [] : []))];
  return <><details className="ai-activity">
    <summary>
      <ChevronRight size={13} /><Terminal size={15} />
      {running ? toolLabel(running.tool, ko) + (ko ? ' 중…' : '…') : ko ? '작업 ' + items.length + (complete ? '개 완료' : '개') : (complete ? 'Completed steps · ' : 'Steps · ') + items.length}
      {skills.length > 0 && <span> · {skills.join(', ')}</span>}
    </summary>
    <ol>{items.map(step => {
      const Icon = step.status === 'running' ? LoaderCircle : step.status === 'done' ? Check : CircleAlert;
      return <li key={step.index} data-status={step.status}>
        <Icon size={14} />
        <div>
          <strong>{toolLabel(step.tool, ko)}</strong>
          {step.count !== undefined && step.tool !== 'get_skill' && <> · {step.count}{ko ? '개' : ''}</>}
          {reasons[step.reason] && <> · {reasons[step.reason]}</>}
          {step.status === 'error' && (ko ? ' · 실패' : ' · Failed')}
          {step.status === 'declined' && (ko ? ' · 삭제 안 함' : ' · Not deleted')}
          {step.status === 'confirm' && (ko ? ' · 승인 대기' : ' · Awaiting approval')}
          {step.status === 'stopped' && (ko ? ' · 중단' : ' · Stopped')}
          <small>{step.tool === 'project_context' ? '' : 'MCP · '}{step.tool}</small>
          {!!step.titles?.length && <p>{step.titles.join(', ')}</p>}
          {step.guide && <p>{step.guide}</p>}
        </div>
      </li>;
    })}</ol>
  </details>
  {waiting && request && <DeleteApproval key={waiting.index} step={waiting} request={request} ko={ko} />}</>;
}

function DeleteApproval({ step, request, ko }: { step: AiActivity; request: string; ko: boolean }) {
  const [sent, setSent] = useState(false);
  const [failed, setFailed] = useState(false);
  const answer = async (approve: boolean) => {
    setSent(true);
    setFailed(false);
    try {
      await dispatch('ai_confirm', { request, index: step.index, approve });
    } catch {
      setSent(false);
      setFailed(true);
    }
  };
  return <div className="ai-approval" role="group" aria-label={ko ? '삭제 승인' : 'Approve deletion'}>
    <p><strong>{toolLabel(step.tool, ko)}</strong> · {step.titles?.[0]}</p>
    <small>{failed ? (ko ? '응답을 전달하지 못했습니다. 다시 누르세요.' : 'Could not send your answer. Try again.')
      : step.tool === 'delete_document' ? (ko ? '문서를 휴지통으로 옮깁니다. 2분 30초 안에 승인하지 않으면 그대로 둡니다.' : 'Moves the document to the trash. Kept unless approved within 2 minutes 30 seconds.')
        : ko ? '2분 30초 안에 승인하지 않으면 그대로 둡니다.' : 'Kept unless approved within 2 minutes 30 seconds.'}</small>
    <div className="button-row">
      <button className="button secondary compact" disabled={sent} onClick={() => void answer(false)}>{ko ? '유지' : 'Keep'}</button>
      <button className="button danger compact" disabled={sent} onClick={() => void answer(true)}>{ko ? '삭제' : 'Delete'}</button>
    </div>
  </div>;
}
