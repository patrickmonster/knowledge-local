import { useCallback, useEffect, useRef, useState } from 'react';
import { dispatch } from '../api';
import { ErrorText, Markdown, useResource } from '../components/ui';
import { useKnowledgeLanguage } from './knowledgeLanguage';

const elements = new Set('div main section article header footer nav aside span p h1 h2 h3 h4 h5 h6 ul ol li dl dt dd table caption thead tbody tfoot tr th td strong em b i small code pre blockquote figure figcaption br hr img button label input select option textarea a'.split(' '));
const ignored = new Set(['script', 'style', 'iframe', 'object', 'embed', 'link', 'meta', 'base', 'svg', 'math', 'template', 'noscript']);
const properties = /^(?:--[a-z0-9-]+|color|background(?:-color)?|border(?:-[a-z-]+)?|box-shadow|opacity|font(?:-[a-z-]+)?|line-height|letter-spacing|text-(?:align|decoration|transform|overflow|shadow)|white-space|overflow(?:-[xy])?|display|gap|row-gap|column-gap|flex(?:-[a-z-]+)?|grid(?:-[a-z-]+)?|align-[a-z-]+|justify-[a-z-]+|place-[a-z-]+|(?:min-|max-)?(?:width|height)|(?:padding|margin)(?:-[a-z-]+)?|box-sizing|list-style-type|vertical-align|position|top|bottom|left|right|transform|object-fit)$/i;
const safeFunctions = new Set(['rgb','rgba','hsl','hsla','oklab','oklch','calc','min','max','clamp','var','repeat','minmax','fit-content','translate','translatex','translatey','scale','rotate','linear-gradient','radial-gradient']);
function declarations(source: string) {
  return source.split(';').flatMap((declaration) => {
    const colon = declaration.indexOf(':');
    if (colon < 0) return [];
    const name = declaration.slice(0, colon).trim();
    const value = declaration.slice(colon + 1).trim();
    if (!properties.test(name) || !/^[\w\s#%.,+*/()!-]+$/.test(value) ||
      [...value.matchAll(/([\w-]+)\s*\(/g)].some((match) => !safeFunctions.has(match[1].toLowerCase())) ||
      (name.toLowerCase() === 'position' && !/^(relative|absolute|static)$/.test(value))) return [];
    return [`${name}:${value}`];
  }).join(';');
}

export function restrictCss(css: string) {
  // Only flat selector rules and allowlisted declaration syntax reach the Shadow DOM.
  return [...css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)].flatMap(([, selector, block]) => {
    const scoped = selector.trim().replace(/(^|[\s,])(?::root|html|body)(?=[\s.#,:>+~]|$)/g, '$1.preview-root');
    if (!/^[\w\s.#,>+~*:-]+$/.test(scoped) || /:(host|host-context|has|state)\b|::/i.test(scoped)) return [];
    const safe = declarations(block);
    return safe ? [`${scoped}{${safe}}`] : [];
  }).join('\n');
}

function populate(target: HTMLElement, source: string, jsx: boolean) {
  const tpl = document.createElement('template');
  tpl.innerHTML = jsx ? source.replace(/\{\/\*[\s\S]*?\*\/\}/g, '')
    .replace(/className\s*=\s*\{\x60([^\x60]*)\x60\}/g, (_, value: string) => `class="${value.replace(/\$\{[^}]*\}/g, '').replace(/"/g, '&quot;')}"`)
    .replace(/\bclassName\s*=/g, 'class=').replace(/\bhtmlFor\s*=/g, 'for=')
    .replace(/\{[^{}]*\}/g, '') : source;
  let remaining = 3000;
  const append = (parent: HTMLElement, children: NodeListOf<ChildNode>, depth: number) => {
    if (depth > 40) return;
    for (const node of children) {
      if (--remaining < 0) return;
      if (node.nodeType === Node.TEXT_NODE) { parent.append(document.createTextNode(node.textContent ?? '')); continue; }
      if (!(node instanceof Element) || ignored.has(node.localName)) continue;
      if (!elements.has(node.localName)) { append(parent, node.childNodes, depth + 1); continue; }
      const safe = document.createElement(node.localName === 'a' ? 'span' : node.localName);
      for (const name of ['class', 'title', 'alt', 'placeholder', 'aria-label', 'colspan', 'rowspan']) {
        const value = node.getAttribute(name);
        if (value) safe.setAttribute(name, value);
      }
      const style = declarations(node.getAttribute('style') ?? '');
      if (style) safe.setAttribute('style', style);
      if (safe instanceof HTMLImageElement) {
        const src = node.getAttribute('src') ?? '';
        if (/^data:image\/(?:png|jpeg|gif|webp);base64,[a-z0-9+/=]+$/i.test(src)) safe.src = src;
      }
      if (safe instanceof HTMLInputElement || safe instanceof HTMLButtonElement || safe instanceof HTMLSelectElement || safe instanceof HTMLTextAreaElement) safe.disabled = true;
      parent.append(safe);
      append(safe, node.childNodes, depth + 1);
    }
  };
  append(target, tpl.content.childNodes, 0);
}

function Preview({ source, config, projectId, jsx }: { source: string; config: string; projectId: string; jsx: boolean }) {
  const text = useKnowledgeLanguage();
  const [width, setWidth] = useState(config.match(/\bwidth=(375|768|1280)\b/)?.[1] ?? 'auto');
  const [dark, setDark] = useState(/\btheme=dark\b/.test(config));
  const [code, setCode] = useState(false);
  const host = useRef<HTMLDivElement>(null);
  const cssName = config.match(/\bcss=("[^"]+"|[^\s]+)/)?.[1]?.replace(/^"|"$/g, '');
  const read = useCallback(() => dispatch('get_design_css', { project_id: projectId, name: cssName! }), [cssName, projectId]);
  const css = useResource(read, Boolean(cssName));
  useEffect(() => {
    if (code || !host.current) return;
    const shadow = host.current.shadowRoot ?? host.current.attachShadow({ mode: 'open' });
    const frame = document.createElement('div');
    frame.className = dark ? 'preview-root dark' : 'preview-root';
    frame.inert = true;
    const style = document.createElement('style');
    style.textContent = '.preview-root{contain:layout paint;overflow:auto;min-height:120px;padding:12px;background:#fff;color:#171717}.preview-root.dark{background:#171717;color:#fff}img{max-width:100%}\n' + restrictCss(css.value ?? '');
    populate(frame, source, jsx);
    shadow.replaceChildren(style, frame);
  }, [code, css.value, dark, jsx, source]);
  return <section className="knowledge-panel">
    <div className="knowledge-actions">
      <button className="text-button" onClick={() => setCode(!code)}>{code ? text('Preview', '미리보기') : text('Code', '코드')}</button>
      <select aria-label={text('Preview width', '미리보기 너비')} value={width} onChange={(event) => setWidth(event.target.value)}>
        {['auto', '375', '768', '1280'].map((option) => <option key={option}>{option}</option>)}
      </select>
      <button className="text-button" onClick={() => setDark(!dark)}>{dark ? text('Light', '라이트') : text('Dark', '다크')}</button>
    </div>
    <ErrorText error={css.error} onRetry={css.refresh} />
    {cssName && css.value === null && <small>{text('CSS attachment not found', 'CSS 첨부 파일을 찾을 수 없습니다')} · {cssName}</small>}
    {code ? <pre>{source}</pre> : <div className="knowledge-preview"><div ref={host} style={{ width: width === 'auto' ? '100%' : `${width}px` }} /></div>}
  </section>;
}

export function DesignMarkdown({ body, projectId }: { body: string; projectId: string }) {
  const fence = /^(`{3,}|~{3,})([^\r\n]*)\r?\n([\s\S]*?)^\1[ \t]*\r?$/gm;
  const parts = [];
  let last = 0;
  for (const match of body.matchAll(fence)) {
    const config = match[2].trim();
    if (!/^(html?|[jt]sx)\s+preview(?:\s|$)/i.test(config)) continue;
    const start = match.index ?? 0;
    parts.push(<Markdown key={`md-${last}`} body={body.slice(last, start)} />);
    parts.push(<Preview key={`preview-${start}-${config}`} config={config} source={match[3]} projectId={projectId} jsx={/^[jt]sx/i.test(config)} />);
    last = start + match[0].length;
  }
  parts.push(<Markdown key={`md-${last}`} body={body.slice(last)} />);
  return <>{parts}</>;
}
