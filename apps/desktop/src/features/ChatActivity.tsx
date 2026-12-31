import { Check, ChevronRight, CircleAlert, LoaderCircle, Terminal } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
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
          {step.status === 'declined' && (step.tool === 'run_terminal' ? (ko ? ' · 실행 안 함' : ' · Not run') : ko ? ' · 삭제 안 함' : ' · Not deleted')}
          {step.status === 'confirm' && (ko ? ' · 승인 대기' : ' · Awaiting approval')}
          {step.status === 'stopped' && (ko ? ' · 중단' : ' · Stopped')}
          <small>{step.tool === 'project_context' ? '' : 'MCP · '}{step.tool}</small>
          {step.command && step.status !== 'confirm' && <pre className="ai-command" dir="ltr">{step.command}</pre>}
          {step.exit_code != null && <small>{ko ? '종료 코드' : 'Exit code'} {step.exit_code}</small>}
          {step.output && <pre className="ai-command" dir="ltr">{step.output}{step.truncated && '…'}</pre>}
          {!!step.titles?.length && <p>{step.titles.join(', ')}</p>}
          {step.guide && <p>{step.guide}</p>}
        </div>
      </li>;
    })}</ol>
  </details>
  {waiting && request && <ToolApproval key={waiting.index} step={waiting} request={request} ko={ko} />}</>;
}

function ToolApproval({ step, request, ko }: { step: AiActivity; request: string; ko: boolean }) {
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => { panel.current?.scrollIntoView({ block: 'nearest' }); }, []);
  const [sent, setSent] = useState(false);
  const [failed, setFailed] = useState(false);
  const answer = async (approve: boolean, remember = false) => {
    setSent(true);
    setFailed(false);
    try {
      const delivered = await dispatch('ai_confirm', { request, index: step.index, approve, ...(remember && { allow_chat: true }) });
      if (!delivered) { setSent(false); setFailed(true); }
    } catch {
      setSent(false);
      setFailed(true);
    }
  };
  if (step.tool === 'run_terminal') return <div ref={panel} className="ai-approval" role="group" aria-label={ko ? '터미널 실행 승인' : 'Approve terminal command'}>
    <strong>{step.shell}</strong>
    <p dir="ltr">{step.preview?.directory}</p>
    <pre className="ai-command" dir="ltr">{step.preview?.command}</pre>
    <small>{ko ? '내 계정 권한으로 실행하며 프로젝트 밖의 파일도 읽거나 변경할 수 있습니다. 네트워크 사용이 가능하며 출력이 AI에 전달됩니다. 계속 허용하면 앱 종료 또는 권한 해제까지 이 대화의 모든 명령이 자동 실행됩니다.'
      : 'Runs with your account permissions, including access to files outside the project and the network. Output goes to the AI. Allowing this chat runs all subsequent commands until revoked or the app quits.'}</small>
    {failed && <small role="alert">{ko ? '승인을 전달하지 못했습니다.' : 'Could not deliver approval.'}</small>}
    <div className="button-row">
      <button className="button secondary compact" disabled={sent} onClick={() => void answer(false)}>{ko ? '거절' : 'Decline'}</button>
      <button className="button secondary compact" disabled={sent || !step.preview} onClick={() => void answer(true)}>{ko ? '한 번 실행' : 'Run once'}</button>
      {step.preview?.can_remember && <button className="button primary compact" disabled={sent} onClick={() => void answer(true, true)}>{ko ? '이 대화에서 계속 허용' : 'Allow for this chat'}</button>}
    </div>
  </div>;
  return <div ref={panel} className="ai-approval" role="group" aria-label={ko ? '삭제 승인' : 'Approve deletion'}>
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

export function TerminalAccess({ chatId, projectId, step }: { chatId: string; projectId: string; step?: AiActivity }) {
  const ko = useLanguage().language === 'ko';
  const [enabled, setEnabled] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let current = true;
    dispatch('ai_terminal_access', { project_id: projectId, chat_id: chatId }).then(value => {
      if (current) { setEnabled(value); setFailed(false); }
    }).catch(() => { if (current) setFailed(true); });
    return () => { current = false; };
  }, [chatId, projectId, step]);
  const revoke = async () => {
    try {
      setEnabled(await dispatch('ai_terminal_access', { project_id: projectId, chat_id: chatId, revoke: true }));
      setFailed(false);
    } catch { setFailed(true); }
  };
  if (!enabled && !failed) return null;
  return <div className="ai-terminal-access">
    <Terminal size={14} />
    {failed ? (ko ? '터미널 권한 확인 실패' : 'Could not verify terminal permission')
      : (ko ? '이 대화에서 터미널 자동 실행 중' : 'Terminal commands allowed in this chat')}
    <button className="text-button" onClick={() => void revoke()}>{ko ? '허용 해제' : 'Revoke'}</button>
  </div>;
}
