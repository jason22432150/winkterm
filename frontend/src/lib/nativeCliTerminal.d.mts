interface Port {
  ready():boolean; capture():()=>boolean; mount(host:HTMLElement):null|(()=>void);
}
interface Registry {
  subscribe(f:()=>void):()=>void; snapshot():number; available(key:string):boolean;
  register(key:string,port:Port):{changed():void;close():void};
  open(key:string,host:HTMLElement,closed:()=>void):null|(()=>void);
}
export function createRegistry():Registry;
export const nativeCliTerminal:Registry;
export type NativeRow={available:boolean;path?:string;provider?:string;native_terminal_available?:boolean;candidates?:string[];native_cursor_profile?:{home:string;local_app_data:string;app_data:string}|null;native_windows?:boolean;native_codex_home?:string|null;native_project?:string|null};
export function nativeLaunchHint(row:NativeRow,project?:string):{shell:"PATH"|"CMD"|"POSIX";command:string};
