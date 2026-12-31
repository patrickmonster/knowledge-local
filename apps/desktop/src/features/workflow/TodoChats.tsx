import { useCallback, useState } from 'react';
import { MessageSquare, Unlink } from 'lucide-react';
import { dispatch, errorMessage, type ChatTarget, type TodoChat } from '../../api';
import { ErrorText, useExternalChanges, useResource } from '../../components/ui';
import { useRetrievalLanguage } from '../retrievalApi';

export function useTodoChats(projectId: string, enabled: boolean, open?: (target: ChatTarget) => void) {
  const links = useResource(useCallback(() => dispatch('list_todo_chats', { project_id: projectId }), [projectId]), enabled);
  useExternalChanges(links.refresh);
  // The latest linked turn comes first. Keep other conversations available in the grouped view.
  const byTodo = new Map<string, TodoChat[]>();
  for (const link of links.value ?? []) {
    const group = byTodo.get(link.todo_id) ?? [];
    group.push(link);
    byTodo.set(link.todo_id, group);
  }
  return { byTodo, open, ...links };
}
export type TodoChats = ReturnType<typeof useTodoChats>;

export function TodoChatLinks({ chats, projectId, todoId, disabled }: {
  chats: TodoChats; projectId: string; todoId: string; disabled: boolean;
}) {
  const l = useRetrievalLanguage();
  const history = useResource(useCallback(() => dispatch('list_ai_chats', { project_id: projectId }), [projectId]));
  useExternalChanges(history.refresh);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const links = chats.byTodo.get(todoId) ?? [];
  const available = history.value?.filter(chat => !links.some(link => link.id === chat.id));
  const change = async (chatId: string, linked: boolean) => {
    if (!chatId) return;
    setBusy(true);
    setError('');
    try {
      await dispatch('set_todo_chat', { project_id: projectId, todo_id: todoId, chat_id: chatId, linked });
      chats.refresh();
    } catch (reason) { setError(errorMessage(reason)); } finally { setBusy(false); }
  };
  if (!history.value?.length && !links.length && !history.error && !chats.error) return null;
  const label = l('기존 채팅 연결', 'Link existing chat');
  return <section className="todo-chat-links">
    <ErrorText error={error || history.error || chats.error} />
    {links.map(link => <div key={link.id}>
      <button className="text-button" disabled={disabled} onClick={() => chats.open?.(link)}>
        <MessageSquare size={14} /><span>{link.title}</span>
      </button>
      <button className="icon-button small" disabled={busy || disabled} aria-label={l('채팅 연결 해제', 'Unlink chat') + ' · ' + link.title}
        onClick={() => void change(link.id, false)}><Unlink size={14} /></button>
    </div>)}
    {!!available?.length && <select aria-label={label} value="" disabled={busy || disabled || chats.loading}
      onChange={event => void change(event.target.value, true)}>
      <option value="">{label}</option>
      {available.map(chat => <option key={chat.id} value={chat.id}>{chat.title} · {chat.provider}</option>)}
    </select>}
  </section>;
}
