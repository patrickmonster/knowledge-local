import { useCallback, useEffect, useId, useMemo, useRef, useState, type RefObject } from 'react';
import type { AiTurn } from '../api';
import { useActions } from '../components/ui';
import { useLanguage } from '../i18n';
import { nextPrompt } from './chatFollowUp';
import { clipboardFiles } from './chatFiles';

type Props = {
  value: string;
  onChange: (text: string) => void;
  onFiles: (files: File[]) => void;
  submit: () => void;
  disabled: boolean;
  hasFiles: boolean;
  composing: RefObject<boolean>;
  lastTurn?: AiTurn;
};

const overlay = 'dialog[open], .chat-usage-button[aria-expanded="true"], .project-popover, .sidebar-open';
const editable = 'input, textarea, select, [contenteditable], [role="textbox"], [role="combobox"], [role="menu"], [role="listbox"]';

export function ChatPrompt({ value, onChange, onFiles, submit, disabled, hasFiles, composing, lastTurn }: Props) {
  const { active = true } = useActions();
  const { t, language } = useLanguage();
  const field = useRef<HTMLTextAreaElement>(null);
  const compositionEnded = useRef(-Infinity);
  const [atEnd, setAtEnd] = useState(true);
  const [dismissed, dismiss] = useState<AiTurn>();
  const id = useId();
  const suggestion = useMemo(() => nextPrompt(lastTurn, language), [lastTurn, language]);
  const visible = !disabled && !hasFiles && lastTurn !== dismissed && (!value || atEnd)
    && suggestion.length > value.length && suggestion.startsWith(value);

  const accept = useCallback(() => {
    if (!visible || composing.current) return;
    onChange(suggestion);
    field.current?.focus();
  }, [visible, composing, onChange, suggestion]);

  useEffect(() => {
    if (!active || disabled) return;
    const focusForTyping = (event: KeyboardEvent) => {
      const input = field.current;
      if (!input || event.defaultPrevented || event.altKey) return;
      const target = event.target;
      if (!(target instanceof HTMLElement) || target.closest(editable) || document.querySelector(overlay)) return;
      if (input.closest('.ai-page')?.querySelector('.ai-model-popup')) return;
      if (event.ctrlKey || event.metaKey) {
        if (event.key.toLowerCase() === 'v' || event.code === 'KeyV') input.focus();
        return;
      }
      if (event.key === 'Tab' && !event.shiftKey && visible && !event.isComposing && !composing.current
        && (target === document.body || target.matches('.ai-log'))) {
        event.preventDefault();
        accept();
        return;
      }
      if (event.key === ' ' && target.closest('button, summary, a, [role="button"]')) return;
      if (event.key.length !== 1 && event.key !== 'Dead' && event.key !== 'Process' && event.keyCode !== 229) return;
      // Let the webview deliver the original keystroke (including IME input) exactly once.
      input.focus();
    };
    window.addEventListener('keydown', focusForTyping);
    return () => window.removeEventListener('keydown', focusForTyping);
  }, [active, disabled, visible, composing, accept]);

  return <div className="chat-prompt">
    <textarea ref={field} aria-label={t('aiPrompt')} aria-describedby={visible ? id + ' ai-privacy' : 'ai-privacy'}
      placeholder={visible ? '' : t(hasFiles ? 'aiFileRequest' : 'aiPrompt')}
      rows={2} readOnly={disabled} maxLength={10000} value={value}
      onPaste={event => {
        if (!active || disabled || event.defaultPrevented) return;
        const files = clipboardFiles(event.clipboardData);
        if (!files.length) return;
        event.preventDefault();
        onFiles(files);
      }}
      onChange={event => {
        setAtEnd(event.currentTarget.selectionStart === event.currentTarget.value.length);
        onChange(event.currentTarget.value);
      }}
      onSelect={event => setAtEnd(event.currentTarget.selectionStart === event.currentTarget.value.length)}
      onCompositionStart={() => { composing.current = true; }}
      onCompositionEnd={() => { composing.current = false; compositionEnded.current = performance.now(); }}
      onKeyUp={event => { if (event.key === 'Enter') compositionEnded.current = -Infinity; }}
      onKeyDown={event => {
        if (composing.current || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
        if (visible && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey) {
          if (event.key === 'Tab' && event.currentTarget.selectionStart === value.length) {
            event.preventDefault();
            accept();
            return;
          }
          if (event.key === 'Escape') {
            event.preventDefault();
            dismiss(lastTurn);
            return;
          }
        }
        if (event.key !== 'Enter') return;
        // WebKit can dispatch compositionend before the Enter that commits the candidate.
        if (performance.now() - compositionEnded.current < 35) { event.preventDefault(); return; }
        if (event.shiftKey) return;
        event.preventDefault();
        if (!event.repeat) submit();
      }} />
    {visible && <>
      <div className="chat-completion" id={id}>
        <span aria-hidden="true">{value}</span>{suggestion.slice(value.length)}
      </div>
      <button type="button" className="chat-complete-key" tabIndex={-1}
        title={t('aiCompletePrompt')} aria-label={t('aiCompletePrompt')}
        onMouseDown={event => event.preventDefault()} onClick={accept}><kbd>Tab</kbd></button>
    </>}
  </div>;
}
