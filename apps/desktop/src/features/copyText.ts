export async function copyText(value: string) {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(value);
      return;
    } catch {
      // 일부 네이티브 WebView에서 Clipboard API를 제공하지 않아 선택 복사를 시도한다.
    }
  }
  const field = document.createElement('textarea');
  const focused = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
  field.value = value;
  field.className = 'clipboard-field';
  field.setAttribute('readonly', '');
  document.body.append(field);
  field.select();
  try {
    if (!document.execCommand('copy')) throw new Error('Clipboard unavailable');
  } finally {
    field.remove();
    focused?.focus();
  }
}
