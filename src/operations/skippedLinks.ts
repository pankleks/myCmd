/** Message after symbolic links were left out of a new ZIP or an extraction, or undefined when none were. */
export function skippedLinksMessage(
  links: number | undefined,
  resultPath: string | undefined,
  extracting = false,
): string | undefined {
  if (!links) return undefined;
  const count = `${links} symbolic link${links === 1 ? ' was' : 's were'} not`;
  if (extracting)
    return `${count} extracted, because links from an archive can point anywhere on your disk.`;
  if (!resultPath)
    return 'No archive was created: all selected items are symbolic links, which ZIP archives do not store.';
  return `${count} added to the ZIP. ZIP archives do not store links.`;
}
