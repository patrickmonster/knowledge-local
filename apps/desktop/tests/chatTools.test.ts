import { expect, test } from 'vitest';
import { toolLabel } from '../src/features/chatTools';

test('도구 이름을 메뉴와 동작으로 표시한다', () => {
  expect(toolLabel('create_todo', true)).toBe('할 일 추가');
  expect(toolLabel('delete_task_prompt', true)).toBe('프롬프트 삭제');
  expect(toolLabel('forget_memory', false)).toBe('Delete memory');
  expect(toolLabel('constructor', true)).toBe('constructor');
});
