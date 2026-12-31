import { Check, ChevronRight, CircleAlert, LoaderCircle, Terminal } from 'lucide-react';
import type { AiActivity } from '../api';
import { useLanguage } from '../i18n';

export function ChatActivity({ items }: { items?: AiActivity[] }) {
  const { language } = useLanguage();
  if (!items?.length) return null;
  const ko = language === 'ko';
  const tools = {
    list_rules: ko ? '작업 규칙 확인' : 'Read project rules',
    list_skills: ko ? '관련 스킬 찾기' : 'Find relevant skills',
    get_skill: ko ? '스킬 지침 읽기' : 'Read skill instructions',
    project_context: ko ? '프로젝트 문서·코드 확인' : 'Read project documents and code',
    search_knowledge: ko ? '문서·코드 추가 검색' : 'Search project knowledge',
  };
  const reasons = {
    name: ko ? '이름 일치' : 'Name match', trigger: ko ? '호출 문구 일치' : 'Trigger match',
    topic: ko ? '주제 일치' : 'Topic match', model: ko ? 'AI 요청' : 'Requested by AI', context: '',
  };
  const running = items.find(step => step.status === 'running');
  const complete = items.every(item => item.status === 'done');
  const skills = [...new Set(items.flatMap(step => step.tool === 'get_skill' ? step.titles ?? [] : []))];
  return <details className="ai-activity">
    <summary>
      <ChevronRight size={13} /><Terminal size={15} />
      {running ? tools[running.tool] + (ko ? ' 중…' : '…') : ko ? '작업 ' + items.length + (complete ? '개 완료' : '개') : (complete ? 'Completed steps · ' : 'Steps · ') + items.length}
      {skills.length > 0 && <span> · {skills.join(', ')}</span>}
    </summary>
    <ol>{items.map(step => {
      const Icon = step.status === 'running' ? LoaderCircle : step.status === 'done' ? Check : CircleAlert;
      return <li key={step.index} data-status={step.status}>
        <Icon size={14} />
        <div>
          <strong>{tools[step.tool]}</strong>
          {step.count !== undefined && step.tool !== 'get_skill' && <> · {step.count}{ko ? '개' : ''}</>}
          {reasons[step.reason] && <> · {reasons[step.reason]}</>}
          {step.status === 'error' && (ko ? ' · 실패' : ' · Failed')}
          {step.status === 'stopped' && (ko ? ' · 중단' : ' · Stopped')}
          <small>{step.tool === 'project_context' ? '' : 'MCP · '}{step.tool}</small>
          {!!step.titles?.length && <p>{step.titles.join(', ')}</p>}
          {step.guide && <p>{step.guide}</p>}
        </div>
      </li>;
    })}</ol>
  </details>;
}
