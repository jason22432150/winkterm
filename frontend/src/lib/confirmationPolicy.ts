export function confirmationWords(locale:string){
  return locale==="zh"?{title:"確認操作",ok:"確認",cancel:"取消"}:
    locale==="fr"?{title:"Confirmer l’action",ok:"Confirmer",cancel:"Annuler"}:
    {title:"Confirm action",ok:"Confirm",cancel:"Cancel"};
}
export type ConfirmationScope={origin:string;href:string;backend:string;access:string};
export function confirmationScopeMatches(expected:ConfirmationScope,current:ConfirmationScope,ownerAlive:boolean){
  return ownerAlive&&expected.origin===current.origin&&expected.href===current.href&&
    expected.backend===current.backend&&expected.access===current.access;
}
