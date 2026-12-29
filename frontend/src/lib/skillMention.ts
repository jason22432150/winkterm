export type SkillMention = {
  start: number;
  end: number;
  query: string;
};

export type MentionSkill = {
  name: string;
  description: string;
  enabled: boolean;
  valid: boolean;
};

function isTokenBreak(char: string | undefined): boolean {
  return char === undefined || /\s/.test(char);
}

/** Find the @mention from @ through the caret, or null when @ is not a trigger. */
export function findSkillMention(text: string, caret: number): SkillMention | null {
  if (caret < 0 || caret > text.length) return null;

  let start = caret;
  while (start > 0 && !isTokenBreak(text[start - 1])) start -= 1;
  if (text[start] !== "@") return null;
  if (start > 0 && !isTokenBreak(text[start - 1])) return null;
  if (caret < start + 1) return null;

  return { start, end: caret, query: text.slice(start + 1, caret) };
}

export function usableSkills(skills: MentionSkill[]): MentionSkill[] {
  return skills.filter((skill) => skill.enabled && skill.valid);
}

export function filterSkillsByNamePrefix(
  skills: MentionSkill[],
  query: string,
): MentionSkill[] {
  const needle = query.toLowerCase();
  return skills.filter((skill) => skill.name.toLowerCase().startsWith(needle));
}

export function insertSkillMention(
  text: string,
  mention: SkillMention,
  name: string,
): { text: string; caret: number } {
  const inserted = `@${name} `;
  return {
    text: text.slice(0, mention.start) + inserted + text.slice(mention.end),
    caret: mention.start + inserted.length,
  };
}
