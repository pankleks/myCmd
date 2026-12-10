export type ViewerLanguage =
  | 'xml'
  | 'markdown'
  | 'json'
  | 'javascript'
  | 'typescript'
  | 'csharp'
  | 'rust'
  | 'c'
  | 'cpp'
  | 'svelte'
  | 'plaintext';

export function isMarkdownFile(extension: string): boolean {
  return ['md', 'markdown', 'mdown', 'mkd'].includes(
    extension.toLowerCase().replace(/^\./, ''),
  );
}

export function isImageFile(extension: string): boolean {
  return (
    isHeicFile(extension) ||
    ['png', 'jpg', 'jpeg', 'gif', 'webp', 'avif', 'bmp', 'svg'].includes(
      extension.toLowerCase().replace(/^\./, ''),
    )
  );
}

export type ModelFormat = 'stl' | '3mf';

/** The 3D model format of a file, or undefined for other files. */
export function modelFormat(extension: string): ModelFormat | undefined {
  const normalized = extension.toLowerCase().replace(/^\./, '');
  return normalized === 'stl' || normalized === '3mf' ? normalized : undefined;
}

export type ModuleFormat = 'mod' | 's3m' | 'xm' | 'it';

/**
 * The tracker module format a file probably has, or undefined for other
 * files. The backend checks the content: `go.mod` is text, not music.
 */
export function moduleFormat(extension: string): ModuleFormat | undefined {
  const normalized = extension.toLowerCase().replace(/^\./, '');
  return ['mod', 's3m', 'xm', 'it'].includes(normalized)
    ? (normalized as ModuleFormat)
    : undefined;
}

/**
 * Video files the viewer plays with the system's media support. Which
 * formats and codecs actually play depends on the platform. `.ts` is
 * TypeScript, not MPEG transport streams.
 */
export function isVideoFile(extension: string): boolean {
  return [
    'mp4',
    'm4v',
    'mov',
    'webm',
    'mkv',
    'ogv',
    'avi',
    'mpg',
    'mpeg',
    '3gp',
    'wmv',
  ].includes(extension.toLowerCase().replace(/^\./, ''));
}

/** Files the F3 viewer pages through and shows in the thumbnail grid. */
export function isGalleryFile(extension: string): boolean {
  return isImageFile(extension) || !!modelFormat(extension);
}

export function isHeicFile(extension: string): boolean {
  return ['heic', 'heif'].includes(extension.toLowerCase().replace(/^\./, ''));
}

export function viewerLanguage(extension: string): ViewerLanguage {
  const original = extension.replace(/^\./, '');
  if (original === 'C' || original === 'H') return 'cpp';
  const normalized = extension.toLowerCase().replace(/^\./, '');
  if (isMarkdownFile(normalized)) return 'markdown';
  switch (normalized) {
    case 'xml':
    case 'xsd':
    case 'xsl':
    case 'xslt':
    case 'svg':
    case 'xaml':
      return 'xml';
    case 'svelte':
      return 'svelte';
    case 'json':
    case 'jsonc':
      return 'json';
    case 'js':
    case 'jsx':
    case 'mjs':
    case 'cjs':
      return 'javascript';
    case 'ts':
    case 'tsx':
    case 'mts':
    case 'cts':
      return 'typescript';
    case 'cs':
    case 'csx':
    case 'cake':
      return 'csharp';
    case 'rs':
    case 'rlib':
      return 'rust';
    case 'c':
    case 'h':
      return 'c';
    case 'cpp':
    case 'cc':
    case 'cxx':
    case 'hpp':
    case 'hh':
    case 'hxx':
      return 'cpp';
    default:
      return 'plaintext';
  }
}
