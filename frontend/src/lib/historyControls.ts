/** Mirror the existing Rust conversation switch/delete admission guards in
 * the visible controls. History confirmation and backend authorization
 * remain independent. No effect on the separate panel close action. */
export function rustHistoryBlock(state:{
  engine:string; isConnected:boolean; isStreaming:boolean; rustToolBusy:boolean; titleBusy:boolean;
}):"disconnected"|"working"|"title"|undefined {
  if(state.engine!=="rust") return;
  if(!state.isConnected) return "disconnected";
  if(state.isStreaming || state.rustToolBusy) return "working";
  if(state.titleBusy) return "title";
}
