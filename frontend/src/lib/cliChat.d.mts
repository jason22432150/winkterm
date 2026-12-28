export type CLIProvider="codex"|"cursor"|"claude";
export type CLIMessage={role:"user"|"assistant";content:string};
export type CLIRow={provider:CLIProvider;available:boolean;native_terminal_available?:boolean;candidates?:string[];chat_selection?:string|null;version?:string;path?:string;chat_capability?:string;vendor_aliases?:string[];recent_models?:string[];usable:boolean};
export const CLI_DEFAULT:string;
export function buildCliMessages(history:CLIMessage[],input:string):CLIMessage[]|null;
export function cliRows(rows:unknown):CLIRow[];
export function modelChoices(row:Pick<CLIRow,"vendor_aliases"|"recent_models">|undefined,catalog:string[]):string[];
