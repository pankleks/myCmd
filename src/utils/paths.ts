/**
 * Splits a local path into its folder and last name ('/a/b.txt' → '/a',
 * 'b.txt'; 'C:\\x.txt' → 'C:\\', 'x.txt'). Undefined for a root or a bare
 * name without a folder.
 */
export function splitPath(
  path: string,
): { parent: string; name: string } | undefined {
  const trimmed = path.replace(/(?<=.)[\\/]+$/, '');
  const end = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
  const name = trimmed.slice(end + 1);
  if (end < 0 || !name || /^[a-zA-Z]:$/.test(name)) return;
  let parent = trimmed.slice(0, end);
  // Keep the root: '/' or 'C:\'.
  if (!parent) parent = trimmed[0];
  else if (/^[a-zA-Z]:$/.test(parent)) parent += trimmed[end];
  return { parent, name };
}

export function displayPath(path: string): string {
  if (path.startsWith('\\\\?\\UNC\\')) return `\\\\${path.slice(8)}`;
  if (path.startsWith('\\\\?\\')) return path.slice(4);
  return path;
}
