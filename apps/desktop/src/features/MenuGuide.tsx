import { useEffect, useRef, useState } from 'react';
import { Channel, invoke } from '@tauri-apps/api/core';
import { ImagePlus, X } from 'lucide-react';
import { dispatch, errorMessage, type AiId, type AiRequest } from '../api';
import { ErrorText, Loading, useResource } from '../components/ui';
import { useLanguage } from '../i18n';
import { menuPrompt, readProposal, type MenuDraft, type MenuProposal } from '../menuGuide';
import { providers, readProviders, usable } from './AiConnections';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import { MenuPreview, MenuRows } from './MenuView';
import { prepareTool } from './menuRuntime';
import { scheduled } from '../menus';
import { MenuCapture } from './MenuCapture';
import { customIcons } from '../navigation';
import './menuGuide.css';

function Preview({ menu }: { menu: MenuDraft }) {
  const { t } = useLanguage();
  const Icon = customIcons[menu.icon];
  const text = useKnowledgeLanguage();
  const [items, setItems] = useState<{ id: string; title: string; body: string }[]>([]);
  return <section className="menu-proposal">
    <h3><Icon size={16} />{menu.name}</h3>
    {menu.layout !== 'list' && !scheduled(menu.layout) && menu.fields.length > 0 && <>
      <p className="config-hint">{text('Try it here. Preview data is discarded.', '직접 입력해 보세요. 미리보기 데이터는 저장되지 않아요.')}</p>
      <MenuCapture menu={menu} rows={items} preview save={async entry => setItems(previous => [{ ...entry, id: crypto.randomUUID() }, ...previous])} />
    </>}
    {items.length ? <MenuRows items={items} menu={menu} /> : <MenuPreview menu={menu} />}
    {menu.fields.map(field => <div className="menu-field-summary" key={field.name}>
      <strong>{field.name}</strong> · {t(`field_${field.type}`)} {field.options?.join(' / ')}
    </div>)}
    {menu.template && <details><summary>{t('menuTemplate')}</summary><pre>{menu.template}</pre></details>}
  </section>;
}

export function MenuGuide({ apply, back, replacing }: {
  apply: (menu: MenuDraft) => void; back: () => void; replacing: boolean;
}) {
  const { t, language, known } = useLanguage();
  const text = useKnowledgeLanguage();
  const status = useResource(readProviders);
  const available = status.value?.filter(usable) ?? [];
  const [selected, setSelected] = useState<AiId>();
  const provider = selected ?? available[0]?.id;
  const [input, setInput] = useState('');
  const [image, setImage] = useState<{ title: string; data: string }>();
  const [originalRequest, setOriginalRequest] = useState<string>();
  const [proposal, setProposal] = useState<MenuProposal>();
  const [error, setError] = useState('');
  const picker = useRef<HTMLInputElement>(null);
  const [picking, setPicking] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const active = useRef('');
  const preparing = useRef<AbortController | null>(null);
  const [operation, setOperation] = useState('');
  const busy = waiting || picking;
  const cancel = () => {
    preparing.current?.abort();
    if (active.current) void dispatch('ai_cancel', { request: active.current }).catch(() => undefined);
    active.current = '';
  };
  useEffect(() => cancel, []);

  const attach = (file: File) => {
    if (busy) return;
    if (!['image/png', 'image/jpeg', 'image/webp'].includes(file.type) || !file.size || file.size > 8 * 1024 * 1024) {
      setError(text('Choose a PNG, JPEG or WebP up to 8 MiB.', '8 MiB 이하의 PNG, JPEG, WebP 이미지를 선택해 주세요.'));
      return;
    }
    setPicking(true);
    setError('');
    const reader = new FileReader();
    reader.onload = () => setImage({ title: file.name, data: String(reader.result).split(',')[1] });
    reader.onerror = () => setError(text('Could not read the image.', '이미지를 읽을 수 없습니다.'));
    reader.onloadend = () => setPicking(false);
    reader.readAsDataURL(file);
  };
  const canAttach = provider === 'codex' || provider === 'claude';

  const ask = async () => {
    const message = input.trim();
    if (!provider || busy || (!message && !image)) return;
    let request = crypto.randomUUID();
    const controller = new AbortController();
    preparing.current = controller;
    active.current = request;
    setWaiting(true);
    setOperation(t('aiThinking'));
    setError('');
    try {
      let previous = proposal;
      for (let attempt = 0; attempt < 2; attempt++) {
        const retry = 'The proposed dependency or its integration failed to load. Choose a different compatible package or published version, update the code and preserve the requested behavior. If unavailable, explain it and leave out the broken tool.';
        const args: AiRequest = {
          request, provider, project_id: null,
          prompt: menuPrompt(language, attempt ? retry : message, previous, originalRequest || (attempt ? message : undefined)),
          images: !attempt && image ? [image.data] : [],
        };
        const { answer } = await invoke<{ answer: string }>('ai_ask', { args, onDelta: new Channel() });
        if (controller.signal.aborted) return;
        const next = readProposal(answer);
        if (!next) {
          setError(text('The reply did not fit the menu format. Try again or edit manually.', '메뉴 형식에 맞지 않는 답변입니다. 다시 요청하거나 직접 입력해 주세요.'));
          return;
        }
        if (next.menu?.tool) {
          setOperation(text('Checking libraries… ', '라이브러리 확인 중… ') + next.menu.tool.packages.join(', '));
          try {
            await prepareTool(next.menu.tool, controller.signal);
          } catch (reason) {
            if (controller.signal.aborted) return;
            if (attempt) throw reason;
            // Do not send library source, errors, entered values or records to the AI.
            previous = next;
            active.current = request = crypto.randomUUID();
            setOperation(text('Trying another library…', '다른 라이브러리를 찾고 있어요…'));
            continue;
          }
          if (controller.signal.aborted) return;
        }
        if (!proposal && message) setOriginalRequest(message);
        setProposal(next);
        setInput('');
        setImage(undefined);
        return;
      }
    } catch (reason) {
      if (!controller.signal.aborted) setError(known(errorMessage(reason)));
    } finally {
      if (active.current === request) {
        active.current = '';
        preparing.current = null;
        setWaiting(false);
      }
    }
  };

  const draft = proposal?.menu;
  return <div className="menu-guide">
    <div aria-live="polite">
      {proposal ? <>
        <p>{proposal.summary}</p>
        {draft && <Preview key={JSON.stringify(draft)} menu={draft} />}
        {provider && proposal.question && <>
          <strong>{proposal.question}</strong>
          <div className="button-row">{proposal.choices?.map((choice, index) =>
            <button key={index} type="button" className="button secondary compact" disabled={busy}
              onClick={() => setInput(choice)}>{choice}</button>)}</div>
        </>}
      </> : <p>{text('Describe what you want to do. AI selects input tools and libraries and builds a working preview. With Codex or Claude Code, you can also paste a screenshot.',
        '하고 싶은 일을 한 문장으로 적어 주세요. AI가 필요한 입력 도구와 라이브러리를 골라 실제로 써 볼 수 있는 화면을 제안해요. Codex와 Claude Code에서는 스크린샷을 붙여넣어도 돼요.')}</p>}
    </div>
    {status.loading ? <Loading /> : status.error ? <ErrorText error={status.error} onRetry={status.refresh} />
      : !provider ? <p>{t('aiNoProvider')}</p> : <>
        <label className="field"><span>{proposal ? text('Answer or refine the draft', '답변 또는 수정 요청') : text('What do you want to track?', '어떤 화면을 만들고 싶으세요?')}</span>
          <textarea rows={3} autoFocus disabled={busy} value={input} onChange={event => setInput(event.target.value)}
            onPaste={event => {
              const file = event.clipboardData.files[0];
              if (canAttach && file) { event.preventDefault(); attach(file); }
            }}
            placeholder={proposal ? text('Tell AI what to change.', '바꾸고 싶은 내용을 적어 주세요.') :
              text('I want to see where each task stands and what to do next.', '각 일이 어디까지 진행됐고 다음에 뭘 해야 하는지 보고 싶어요.')} />
        </label>
        <div className="button-row">
          <select aria-label={t('aiProvider')} value={provider} disabled={busy || Boolean(image)} onChange={event => setSelected(event.target.value as AiId)}>
            {available.map(({ id }) => <option key={id} value={id}>{providers[id]}</option>)}
          </select>
          <input ref={picker} type="file" hidden accept="image/png,image/jpeg,image/webp" onChange={event => {
            const file = event.target.files?.[0];
            event.target.value = '';
            if (file) attach(file);
          }} />
          {image ? <button type="button" className="text-button" disabled={busy} onClick={() => setImage(undefined)}>
            {image.title} <X size={14} aria-label={t('delete')} /></button>
            : canAttach && <button type="button" className="button compact secondary" disabled={busy} onClick={() => picker.current?.click()}>
              <ImagePlus size={15} />{text('Attach screenshot', '스크린샷 첨부')}</button>}
          {waiting ? <><span role="status">{operation}</span><button type="button" className="text-button" onClick={() => { cancel(); setWaiting(false); }}>{t('cancel')}</button></>
            : <button type="button" className="button primary compact" disabled={busy || (!input.trim() && !image)} onClick={() => void ask()}>
              {draft ? text('Revise draft', '구성안 수정') : text('Suggest a menu', '구성안 받기')}</button>}
        </div>
        <p className="config-hint">{text('The selected AI receives your original request, current input, attached image and last proposal. Project context is excluded.',
          '선택한 AI에 첫 요청과 현재 입력, 첨부 이미지, 직전 구성안을 보냅니다. 프로젝트 자료는 포함하지 않습니다.')}</p>
        <p className="config-hint">{text('When needed, the app downloads public packages from esm.sh and asks AI once for an alternative if loading fails.',
          '필요한 공개 패키지는 esm.sh에서 자동으로 받습니다. 불러오지 못하면 AI에 한 번 더 대안을 요청합니다.')}</p>
      </>}
    <ErrorText error={error} />
    <div className="button-row">
      <button type="button" className="button secondary" onClick={back}>{text('Back to editor', '직접 입력으로 돌아가기')}</button>
      {draft && <button type="button" className="button primary" disabled={busy} onClick={() => apply(draft)}>
        {replacing ? text('Replace form with draft', '입력 내용을 구성안으로 교체') : text('Use draft', '구성안 적용')}</button>}
    </div>
  </div>;
}
