import type { ElectronApi } from '../../shared/types';
import type { AppInfo } from '../../preload';

declare global {
  interface Window {
    appInfo?: AppInfo;
    electronApi?: ElectronApi;
  }
}

export {};
