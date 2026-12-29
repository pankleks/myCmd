export interface FileEntry {
  resource?: import('./providers').PanelLocation;
  name: string;
  path: string;
  type: 'file' | 'directory' | 'symlink';
  extension: string;
  size: number;
  modified?: number;
  hidden: boolean;
  directoryTarget: boolean;
}
export interface SftpProfile {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  directory: string;
  keyPath: string | null;
  auth?: SftpAuth;
}
export type SftpAuth = 'agent' | 'key' | 'password';
export interface SftpConnectRequest {
  profile: SftpProfile;
  auth: SftpAuth;
  password?: string;
  passphrase?: string;
  trustFingerprint?: string;
  /** Identifies the attempt for `cancelSftpConnect`. */
  attempt: string;
}
export type SftpConnectResult =
  | { status: 'hostKey'; fingerprint: string; known?: boolean }
  | { status: 'connected'; id: string; path: string; name: string };
export interface Listing {
  path: string;
  parent?: string;
  entries: FileEntry[];
  skippedEntries?: number;
  warnings?: ListingWarning[];
}
export interface FileProperties extends FileEntry {
  mode: number | null;
  owner: string | null;
  group: string | null;
  readOnly: boolean;
  linkTarget: string | null;
  linkExists: boolean | null;
}
export interface ListingWarning {
  code: string;
  message: string;
  path?: string;
}
export interface Root {
  name: string;
  path: string;
  type: 'drive' | 'mount' | 'home' | 'root';
}
export interface DiskSpace {
  total: number;
  used: number;
  available: number;
}
export type DiskItemKind = 'folders' | 'files';
export interface DiskItem {
  path: string;
  parent: string;
  size: number;
}
/** The largest items of a disk, in descending order. */
export interface DiskAnalysis {
  folders: DiskItem[];
  files: DiskItem[];
  size: number;
  /** Folders and files that could not be read. */
  skipped: number;
}
export type Column = 'name' | 'extension' | 'size' | 'modified';
export interface PanelState {
  readonly visibleRows?: (FileEntry & { parentEntry?: boolean })[];
  path: string;
  parent?: string;
  entries: FileEntry[];
  cursor: number;
  selected: Set<string>;
  sort: { column: Column; direction: 'asc' | 'desc' };
  showHidden: boolean;
  loading: boolean;
  /** Path of the load in progress; a reload of `path` keeps its entries valid. */
  loadingPath?: string;
  error?: string;
  skippedEntries?: number;
  warnings?: ListingWarning[];
  revision: number;
}
