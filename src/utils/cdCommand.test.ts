import { describe, expect, it } from 'vitest';
import { cdTarget } from './cdCommand';

describe('standalone directory commands', () => {
  it('resolves relative and parent paths against the panel', () => {
    expect(cdTarget('cd tools', 'C:\\work')).toBe('C:\\work\\tools');
    expect(cdTarget('cd ..', '/home/work')).toBe('/home/work/..');
    expect(cdTarget('CD /D "D:\\My Files"', 'C:\\work')).toBe('D:\\My Files');
    expect(cdTarget('chdir "my folder"', '/home')).toBe('/home/my folder');
    expect(cdTarget('cd \\tools', 'C:\\work')).toBe('C:\\tools');
    expect(cdTarget('cd "a&b"', '/home')).toBe('/home/a&b');
  });
  it('understands home and Unix quoting', () => {
    expect(cdTarget('cd', '/data')).toBe('~');
    expect(cdTarget('cd ~', '/data')).toBe('~');
    expect(cdTarget('cd ~/My\\ Files', '/data')).toBe('~/My Files');
    expect(cdTarget("cd 'My $5 Dir'", '/data')).toBe('/data/My $5 Dir');
    expect(cdTarget('cd My\\ Dir', '/data')).toBe('/data/My Dir');
    expect(cdTarget('cd ~backup', '/data')).toBe('/data/~backup');
    expect(cdTarget("cd 'a' 'b'", '/data')).toBe("/data/'a' 'b'");
    expect(cdTarget('cd ~', 'C:\\work')).toBe('~');
    expect(cdTarget("cd 'x'", 'C:\\work')).toBe("C:\\work\\'x'");
  });
  it('leaves queries, expansions and compound commands to the shell', () => {
    for (const command of [
      'cd',
      'echo hi',
      'cd foo && dir',
      'cd foo; ls',
      'cd %TEMP%',
      'cd $HOME',
      'cd D:foo',
    ]) {
      expect(cdTarget(command, 'C:\\work')).toBeUndefined();
    }
  });
});
