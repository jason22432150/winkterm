// A provider's untrusted token/partial response is never an executable proposal.
export function sharedDelivery(turn, event, currentConv) {
  if (
    !turn ||
    ![
      "start",
      "thinking",
      "token",
      "usage",
      "end",
      "stopped",
      "error",
    ].includes(event.type)
  )
    return null;
  if (event.type === "start") {
    if (turn.started || event.conv_id !== turn.conv) turn.cancelled = true;
    else turn.started = true;
  }
  if (!["end", "stopped", "error"].includes(event.type))
    return { ended: false, answer: null };
  const text = event.content;
  return {
    ended: true,
    answer:
      event.type === "end" &&
      turn.started &&
      !turn.cancelled &&
      turn.conv === currentConv &&
      typeof text === "string" &&
      text.trim() &&
      new TextEncoder().encode(text).length <= 32768
        ? { id: turn.id, text }
        : null,
  };
}
