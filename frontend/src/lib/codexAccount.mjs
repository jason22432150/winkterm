// The UI consumes only a finite status vocabulary; it must not retain any
// authorization URL, token, account identifier or unknown response fields.
const states = new Set(["connected","not_connected","waiting","failed","expired","cancelled","changed"]);
export function parseAccountState(value) {
  return value && typeof value === "object" && states.has(value.state) ? value.state : "failed";
}
