import { Channel, invoke } from '@tauri-apps/api/core';
import { useSyncExternalStore } from 'react';
import { dispatch, errorMessage, type AiTurn, type ChatSummary, type AiRequest, type AiActivity } from '../api';
import { splitReply } from './chatFollowUp';
import { conversationContext } from './conversationContext';

type Message = Pick<AiTurn, 'question' | 'excerpts' | 'asked_at'> &
  Pick<AiRequest, 'model' | 'effort' | 'images' | 'project_id'> & { encoded?: (string | undefined)[] };

type Job = {
  chat: ChatSummary;
  turns: AiTurn[];
  message: Message;
  request: string;
  answer: string;
  answered_at?: string;
  interruption?: AiTurn['interruption'];
  follow_up?: string;
  activities: AiActivity[];
  state: 'asking' | 'saving' | 'unsaved' | 'failed' | 'paused' | 'done';
  error?: string;
  queue: Message[];
};

// Requests and saves outlive a route change. Keep interrupted text with its own status.
let jobs: Job[] = [];
// A token should only re-render the live reply, not the sidebar or past turns.
const streams = new Map<string, string>();
const subscribers = new Set<() => void>();
function subscribe(listener: () => void) {
  subscribers.add(listener);
  return () => { subscribers.delete(listener); };
}
export const currentJobs = () => jobs;
export const useStream = (request: string) => useSyncExternalStore(subscribe, () => streams.get(request) ?? '');
export const useChatJobs = () => useSyncExternalStore(subscribe, currentJobs);

function publish(next: Job[]) {
  jobs = next;
  subscribers.forEach(listener => listener());
}

export function forgetChat(request: string) {
  streams.delete(request);
  publish(jobs.filter(job => job.request !== request));
}

export function clearChatJobs(projectId?: string) {
  for (const job of jobs) {
    if (projectId && job.chat.project_id !== projectId) continue;
    forgetChat(job.request);
    if (job.state === 'asking') void dispatch('ai_cancel', { request: job.request }).catch(() => undefined);
  }
}

function update(request: string, patch: Partial<Job>) {
  const current = jobs.find(job => job.request === request);
  if (!current) return;
  const next = { ...current, ...patch };
  publish(jobs.map(job => job === current ? next : job));
  return next;
}

export function removeQueued(request: string, index: number) {
  const job = jobs.find(item => item.request === request);
  if (!job) return;
  const queue = job.queue.filter((_, i) => i !== index);
  update(request, { queue, state: job.state === 'paused' && !queue.length ? 'done' : job.state });
}

export function sendMessage(chat: ChatSummary, turns: AiTurn[], message: Message) {
  const job = jobs.find(item => item.chat.id === chat.id);
  if (job && job.state !== 'done' && job.state !== 'failed' && job.state !== 'paused') {
    update(job.request, { queue: [...job.queue, message] });
    return;
  }
  if (job?.state === 'failed' && !job.turns.length) chat = { ...chat, title: message.question.slice(0, 80) };
  start(chat, job?.turns ?? turns, message, job?.queue ?? []);
}

function start(chat: ChatSummary, turns: AiTurn[], message: Message, queue: Message[]) {
  message = { ...message, asked_at: new Date().toISOString() };
  const job: Job = { chat, turns, message, request: crypto.randomUUID(), answer: '', activities: [], state: 'asking', queue };
  publish([job, ...jobs.filter(item => item.chat.id !== chat.id)]);
  void ask(job);
}

async function ask({ request, message, chat, turns }: Job) {
  const { question, excerpts, encoded, asked_at, ...options } = message;
  // Keep raw binary data in the outgoing request only, just like native image inputs.
  const outgoing = excerpts.map((item, i) => encoded?.[i] ? { ...item, base64: encoded[i] } : item);
  const prompt = JSON.stringify({ ...conversationContext(turns), excerpts: outgoing, question });
  let partial = '';
  let frame = 0;
  let finished = false;
  try {
    const onDelta = new Channel<string | AiActivity>(delta => {
      if (finished) return;
      if (typeof delta !== 'string') {
        const job = jobs.find(item => item.request === request);
        if (job) {
          const activities = [...job.activities];
          activities[delta.index] = delta;
          update(request, { activities });
        }
        return;
      }
      partial += delta;
      if (!frame) frame = requestAnimationFrame(() => {
        frame = 0;
        if (!jobs.some(job => job.request === request)) return;
        streams.set(request, splitReply(partial, true).answer);
        subscribers.forEach(listener => listener());
      });
    });
    const { answer: raw, activities = [] } = await invoke<{ answer: string; activities: AiActivity[] }>('ai_ask', {
      args: { provider: chat.provider, chat_id: chat.id, request, prompt, suggest_follow_up: true, ...options }, onDelta,
    });
    const { answer, follow_up } = splitReply(raw);
    persist({ answer, follow_up, activities });
  } catch (reason) {
    const activities = jobs.find(item => item.request === request)?.activities.map(item =>
      item.status === 'running' || item.status === 'confirm' ? { ...item, preview: undefined, status: 'stopped' as const } : item) ?? [];
    const error = errorMessage(reason);
    const { answer } = splitReply(partial, true);
    if (answer.trim() && error !== 'aiCancelled') {
      persist({ answer, activities, interruption: error === 'aiTimeout' ? 'timeout' : 'error' });
    } else {
      update(request, { state: 'failed', answer, activities, error });
    }
  } finally {
    finished = true;
    streams.delete(request);
    cancelAnimationFrame(frame);
  }

  function persist(reply: Pick<Job, 'answer' | 'activities' | 'follow_up' | 'interruption'>) {
    const pending = update(request, { ...reply, answered_at: new Date().toISOString(), state: 'saving', message: { asked_at, question, excerpts, project_id: options.project_id } });
    if (pending) void save(pending);
  }
}

async function save({ request, chat, turns, message, answer, follow_up, activities, interruption, answered_at }: Job) {
  const turn = { asked_at: message.asked_at, answered_at, question: message.question, excerpts: message.excerpts, answer, follow_up, activities, interruption };
  try {
    const { id, provider, project_id } = chat;
    const saved = await dispatch('save_ai_turn', { id, provider, project_id, ...turn, request });
    const job = jobs.find(item => item.request === request);
    if (!job) return;
    const history = [...turns, turn];
    if (job.queue.length && interruption) update(request, { state: 'paused', chat: saved, turns: history });
    else if (job.queue.length) start(saved, history, job.queue[0], job.queue.slice(1));
    else update(request, { state: 'done', chat: saved, turns: history });
  } catch {
    update(request, { state: 'unsaved' });
  }
}

export function retry(job: Job) {
  if (job.state === 'failed') start(job.chat, job.turns, job.message, job.queue);
  if (job.state === 'unsaved' && update(job.request, { state: 'saving' })) void save(job);
}

export function advanceQueue(job: Job) {
  if (job.queue.length) start(job.chat, job.turns, job.queue[0], job.queue.slice(1));
  else if (job.turns.length) update(job.request, { state: 'done' });
  else forgetChat(job.request);
}
