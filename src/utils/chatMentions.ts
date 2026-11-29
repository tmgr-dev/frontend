export interface MentionQuery {
	start: number;
	query: string;
}

export const findMentionQuery = (
	text: string,
	caret: number,
): MentionQuery | null => {
	const match = /(^|\s)@([^\s@]*)$/.exec(text.slice(0, caret));
	if (!match) return null;
	return { start: caret - match[2].length - 1, query: match[2] };
};

export const insertMention = (
	text: string,
	caret: number,
	mention: MentionQuery,
	name: string,
): { text: string; caret: number } => {
	const inserted = `@${name} `;
	return {
		text: text.slice(0, mention.start) + inserted + text.slice(caret),
		caret: mention.start + inserted.length,
	};
};

export interface MentionableMember {
	id: number;
	name: string;
}

const escapeRegExp = (text: string) =>
	text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

// Code, links and URLs: a `@Name` there is not a mention and is never rewritten. Each part scans to its own closing
// delimiter only, so malformed input stays linear.
const PROTECTED = new RegExp(
	[
		'(```|~~~)[\\s\\S]*?(?:\\1|(?![\\s\\S]))', // fenced code, to the end when unclosed
		'(`+)[^`]*?\\2', // inline code, any number of backticks
		'\\[[^[\\]\\n]*\\]\\((?:[^()\\n]|\\([^()\\n]*\\))*\\)', // [text](url), one level of parentheses in the url
		'\\[[^[\\]\\n]*\\]\\[[^[\\]\\n]*\\]', // [text][ref]
		'^[ \\t]*\\[[^[\\]\\n]+\\]:[^\\n]*', // [ref]: url
		'<[^<>\\s]*>', // autolink
		'https?:\\/\\/\\S+', // bare URL
	].join('|'),
	'gm',
);

/** Runs {@code transform} on the prose of a markdown text, leaving code, links and URLs as they are. */
const mapProse = (body: string, transform: (prose: string) => string) => {
	let out = '';
	let last = 0;
	for (const match of body.matchAll(PROTECTED)) {
		out += transform(body.slice(last, match.index)) + match[0];
		last = (match.index ?? 0) + match[0].length;
	}
	return out + transform(body.slice(last));
};

const WORD = '[\\p{L}\\p{M}\\p{N}_]';

// `@Name` as a whole token: after a start or a non-word character (kept in group 1, so no lookbehind, which Safari
// before 16.4 cannot parse), and not followed by a letter, mark or digit (`@Annabel` is not `@Ann`).
const tokenPattern = (names: string[], flags = 'u') =>
	new RegExp(
		`(^|[^\\p{L}\\p{M}\\p{N}_])@(${names.map(escapeRegExp).join('|')})(?!${WORD})`,
		flags,
	);

/**
 * Comment mentions (TM-1136): the people the text names as `@Name` tokens outside code and links. Longest names first,
 * so `@Ann Lee` is never also `@Ann`. A name counts for the members picked from the list under it, or, when none was
 * picked, for the one member who has it; a name two people share and nobody picked counts for no one.
 */
export const mentionsInBody = (
	members: MentionableMember[],
	body: string,
	picked: MentionableMember[] = [],
): { kind: 'user'; id: number }[] => {
	// A NUL in place of code or a link keeps `@Ann` + code + `Lee` from reading as `@Ann Lee`.
	let prose = body.replace(PROTECTED, '\u0000');
	const named = members.filter((m) => m.name?.trim());
	const pickedIds = new Set(picked.map((m) => m.id));
	const names = [...new Set(named.map((m) => m.name))].sort(
		(a, b) => b.length - a.length,
	);
	const found: number[] = [];
	for (const name of names) {
		if (!tokenPattern([name]).test(prose)) continue;
		const owners = named.filter((m) => m.name === name);
		const chosen = owners.filter((m) => pickedIds.has(m.id));
		found.push(
			...(chosen.length ? chosen : owners.length === 1 ? owners : []).map(
				(m) => m.id,
			),
		);
		prose = prose.replace(tokenPattern([name], 'gu'), '$1\u0000');
	}
	return [...new Set(found)].map((id) => ({ kind: 'user' as const, id }));
};

const MARKDOWN_SENSITIVE = /[*_`[\]<>\\]/;

/** Bold `@Name` tokens for the given names, outside code and links; names with markdown characters stay as typed. */
export const emphasizeMentions = (body: string, names: string[]): string => {
	const safe = [...new Set(names)]
		.filter((name) => name?.trim() && !MARKDOWN_SENSITIVE.test(name))
		.sort((a, b) => b.length - a.length);
	if (!safe.length) return body;
	const pattern = tokenPattern(safe, 'gu');
	// One pass, longest names first, so `@Ann Lee` is not wrapped again as `@Ann`.
	return mapProse(body, (prose) => prose.replace(pattern, '$1**@$2**'));
};
