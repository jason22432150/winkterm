export type SharedTurn={id:string;conv:string;started:boolean;cancelled:boolean};
export function sharedDelivery(turn:SharedTurn|null,event:{type:string;content?:string;conv_id?:string},currentConv:string):
  {ended:boolean;answer:{id:string;text:string}|null}|null;
