import { describe, expect, it } from 'vitest';
import { joinBody, menuBody, readMenus, setProperty, splitBody, type CustomMenu } from '../src/menus';

const menu: CustomMenu = {
  id: 'abc', name: '고객', icon: 'users', template: '## 메모',
  fields: [{ name: '담당자', type: 'text' }, { name: '등급', type: 'select', options: ['A', 'B'] }],
};

describe('custom menus', () => {
  it('새 항목 본문에 필드와 템플릿을 넣는다', () => {
    expect(splitBody(menuBody(menu))).toEqual({ properties: [['담당자', ''], ['등급', '']], content: '## 메모' });
  });

  it('필드를 바꿔도 본문과 입력 중인 공백, 정의에서 뺀 값을 보존한다', () => {
    const body = joinBody([['이전 필드', '값: 1']], '---\n본문');
    const next = setProperty(body, '담당자', '홍 ');
    expect(splitBody(next)).toEqual({ properties: [['이전 필드', '값: 1'], ['담당자', '홍 ']], content: '---\n본문' });
  });

  it('front matter가 아닌 구분선은 본문으로 둔다', () => {
    const body = '---\n일반 문장\n---\n';
    expect(splitBody(body)).toEqual({ properties: [], content: body });
  });

  it('형식이 다른 설정은 무시한다', () => {
    expect(readMenus([null, { id: 1 }, menu])).toEqual([menu]);
    expect(readMenus(undefined)).toEqual([]);
  });
});
