import { displayPath } from './paths';

/** Only intercept standalone directory changes, never compound shell commands. */
export function cdTarget(command: string, cwd: string): string | undefined {
  const base = displayPath(cwd);
  const windows = /^[a-z]:[\\/]/i.test(base) || base.startsWith('\\\\');
  // In a Unix shell a bare `cd` goes home; in cmd.exe it prints the folder.
  if (!windows && /^\s*cd\s*$/.test(command)) return '~';
  const match = /^\s*(?:cd|chdir)\s+(?:\/d\s+)?(.+?)\s*$/i.exec(command);
  if (!match) return undefined;
  let target = match[1];
  if (!windows && /^'[^']+'$/.test(target)) {
    // Everything is literal between single quotes.
    target = target.slice(1, -1);
  } else {
    const quoted = /^"[^"]*"$/.test(target);
    if (!quoted && /[&|<>;"`]/.test(target)) return undefined;
    if (quoted) target = target.slice(1, -1);
    if (!target || /[%$]/.test(target)) return undefined;
    // The backend knows the home folder.
    if (!quoted && /^~(?:[\\/]|$)/.test(target)) {
      return windows ? target : unescape(target);
    }
    if (!quoted && !windows) target = unescape(target);
  }
  if (/^[a-z]:[\\/]/i.test(target) || target.startsWith('\\\\')) return target;
  // Drive-relative paths need shell drive-state semantics we do not have.
  if (/^[a-z]:/i.test(target)) return undefined;
  if (windows) {
    if (/^[\\/]/.test(target)) {
      const drive = /^[a-z]:/i.exec(base)?.[0];
      return drive ? `${drive}${target}` : undefined;
    }
    return `${base.replace(/[\\/]$/, '')}\\${target}`;
  }
  return target.startsWith('/')
    ? target
    : `${base.replace(/\/$/, '')}/${target}`;
}

/** `My\ Files` in a Unix shell is the name `My Files`. */
function unescape(target: string): string {
  return target.replace(/\\(.)/g, '$1');
}
