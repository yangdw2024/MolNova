export const VERSION: string;
export function ensureBinary(cacheDir?: string): Promise<string>;
export function launch(args?: string[]): Promise<number>;
