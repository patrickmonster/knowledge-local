import { dispatch, errorMessage } from '../api';

export function clipboardFiles(data: DataTransfer): File[] {
  // Capture the File objects synchronously while the paste event grants access.
  if (data.files.length) return Array.from(data.files);
  const files: File[] = [];
  for (const item of data.items) {
    if (item.kind !== 'file') continue;
    const file = item.getAsFile();
    if (file) files.push(file);
  }
  return files;
}

function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const url = String(reader.result);
      resolve(url.slice(url.indexOf(',') + 1));
    };
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

export async function pastedFiles(files: File[]) {
  const results = [];
  // Process one file at a time so a large paste doesn't encode every file at once.
  for (const file of files) {
    const name = file.name || (file.type.startsWith('image/') ? 'image.' + file.type.slice(6) : 'file');
    try {
      const entries = await dispatch('ai_paste_file', { name, data_base64: await readBase64(file) });
      for (const entry of entries) results.push(entry);
    } catch (reason) {
      results.push({ error: name + ' · ' + errorMessage(reason) });
    }
  }
  return results;
}
