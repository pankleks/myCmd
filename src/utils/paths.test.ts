import { describe, expect, it } from 'vitest';
import { displayPath, splitPath } from './paths';

describe('splitPath', () => {
  it('splits POSIX and Windows paths into folder and name', () => {
    expect(splitPath('/home/me/notes.txt')).toEqual({
      parent: '/home/me',
      name: 'notes.txt',
    });
    expect(splitPath('/notes.txt')).toEqual({ parent: '/', name: 'notes.txt' });
    expect(splitPath('C:\\Users\\me\\a b.txt')).toEqual({
      parent: 'C:\\Users\\me',
      name: 'a b.txt',
    });
    expect(splitPath('C:\\a.txt')).toEqual({ parent: 'C:\\', name: 'a.txt' });
    expect(splitPath('~/a.txt')).toEqual({ parent: '~', name: 'a.txt' });
    expect(splitPath('/home/me/')).toEqual({ parent: '/home', name: 'me' });
    expect(splitPath('\\\\server\\share\\x.txt')).toEqual({
      parent: '\\\\server\\share',
      name: 'x.txt',
    });
  });

  it('has nothing to split for roots and bare names', () => {
    for (const path of ['/', 'C:\\', 'C:', 'notes.txt', ''])
      expect(splitPath(path), path).toBeUndefined();
  });
});

describe('displayPath', () => {
  it('strips the Windows verbatim prefix', () => {
    expect(displayPath('\\\\?\\D:\\Git')).toBe('D:\\Git');
    expect(displayPath('\\\\?\\C:\\Users\\root')).toBe('C:\\Users\\root');
  });

  it('converts device UNC paths to regular UNC paths', () => {
    expect(displayPath('\\\\?\\UNC\\server\\share')).toBe('\\\\server\\share');
  });

  it('leaves regular paths untouched', () => {
    expect(displayPath('D:\\Git')).toBe('D:\\Git');
    expect(displayPath('/home/user')).toBe('/home/user');
    expect(displayPath('\\\\server\\share')).toBe('\\\\server\\share');
    expect(displayPath('')).toBe('');
  });
});
