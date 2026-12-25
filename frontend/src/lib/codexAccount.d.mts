export type AccountState="connected"|"not_connected"|"waiting"|"failed"|"expired"|"cancelled"|"changed";
export function parseAccountState(value:unknown):AccountState;
