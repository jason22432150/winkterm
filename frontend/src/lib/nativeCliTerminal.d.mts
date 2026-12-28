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
export function nativeLaunchHint(row:{available:boolean;path?:string;provider?:string;native_terminal_available?:boolean;candidates?:string[]}):{shell:"PATH"|"PowerShell"|"POSIX";command:string};
