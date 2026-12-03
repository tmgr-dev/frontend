import { reactive } from 'vue';
import { managerOpenApps } from './api';
import type { VoiceCommand } from './stt/commandRouter';

export interface OpenAppEntry {
	id: string;
	label: string;
}

export interface OpenApps {
	supported: boolean;
	browsers: OpenAppEntry[];
	editors: OpenAppEntry[];
	finder: boolean;
}

export type OpenBrowserId =
	| 'chrome'
	| 'safari'
	| 'firefox'
	| 'arc'
	| 'brave'
	| 'edge'
	| 'zen'
	| 'opera'
	| 'vivaldi';

export type OpenEditorId = 'vscode' | 'cursor' | 'zed';

export type OpenInScope = { links: boolean; paths: boolean };

export interface OpenInTarget {
	kind: 'link' | 'path';
	value: string;
}

export interface OpenMessage {
	id: string;
	body: string;
	roomLocal: boolean;
}

export interface LastLink {
	messageId: string;
	url: string;
}

export interface LastPath {
	messageId: string;
	value: string;
	roomLocal: boolean;
}

export const BROWSER_ALIASES: Readonly<Record<string, OpenBrowserId>> = {
	хром: 'chrome',
	хроме: 'chrome',
	chrome: 'chrome',
	'google chrome': 'chrome',
	сафари: 'safari',
	safari: 'safari',
	файрфокс: 'firefox',
	файрфоксе: 'firefox',
	firefox: 'firefox',
	арк: 'arc',
	arc: 'arc',
	брейв: 'brave',
	брэйв: 'brave',
	brave: 'brave',
	эдж: 'edge',
	edge: 'edge',
	'microsoft edge': 'edge',
	зен: 'zen',
	zen: 'zen',
	опера: 'opera',
	opera: 'opera',
	вивальди: 'vivaldi',
	vivaldi: 'vivaldi',
};

export const EDITOR_ALIASES: Readonly<Record<string, OpenEditorId | 'finder'>> =
	{
		'вс код': 'vscode',
		'vs code': 'vscode',
		vscode: 'vscode',
		'visual studio code': 'vscode',
		код: 'vscode',
		курсор: 'cursor',
		курсоре: 'cursor',
		cursor: 'cursor',
		зед: 'zed',
		zed: 'zed',
		файндер: 'finder',
		файндере: 'finder',
		финдер: 'finder',
		финдере: 'finder',
		finder: 'finder',
	};

export const APP_LABELS: Readonly<Record<string, string>> = {
	chrome: 'Chrome',
	safari: 'Safari',
	firefox: 'Firefox',
	arc: 'Arc',
	brave: 'Brave',
	edge: 'Edge',
	zen: 'Zen',
	opera: 'Opera',
	vivaldi: 'Vivaldi',
	vscode: 'VS Code',
	cursor: 'Cursor',
	zed: 'Zed',
	finder: 'Finder',
};

export const appLabel = (idOrWord: string): string =>
	Object.prototype.hasOwnProperty.call(APP_LABELS, idOrWord)
		? APP_LABELS[idOrWord]
		: idOrWord;

const SEGMENT = '[^\\s/\\\\"\'`<>()\\[\\]{}|*?,;:!]+';
const PATH_TOKEN = new RegExp(
	`(?<=^|[\\s(\\["'\`])\\/${SEGMENT}(?:\\/${SEGMENT})+`,
	'g',
);
const EXACT_PATH = new RegExp(`^\\/${SEGMENT}(?:\\/${SEGMENT})+$`);
const LINK_TOKEN = /https?:\/\/[^\s<>"'`]+/g;
const TRAILING_PATH_PUNCT = /[.]+$/;
const TRAILING_LINK_PUNCT = /[.,;:!?'"]+$/;

const pathSegmentsValid = (value: string): boolean =>
	value
		.split('/')
		.slice(1)
		.every((seg) => seg !== '.' && seg !== '..');

export const isAbsolutePath = (value: string): boolean =>
	EXACT_PATH.test(value) && pathSegmentsValid(value);

export const isWebUrl = (href: string): boolean => {
	try {
		const parsed = new URL(href.trim());
		return (
			(parsed.protocol === 'http:' || parsed.protocol === 'https:') &&
			parsed.hostname.length > 0
		);
	} catch {
		return false;
	}
};

export const findPathSpans = (
	text: string,
): Array<{ start: number; end: number; value: string }> => {
	const spans: Array<{ start: number; end: number; value: string }> = [];
	for (const m of text.matchAll(PATH_TOKEN)) {
		const start = m.index ?? 0;
		const value = m[0].replace(TRAILING_PATH_PUNCT, '');
		if (!isAbsolutePath(value)) continue;
		spans.push({ start, end: start + value.length, value });
	}
	return spans;
};

const trimLinkTail = (raw: string): string => {
	let value = raw.replace(TRAILING_LINK_PUNCT, '');
	while (value.endsWith(')') && count(value, ')') > count(value, '(')) {
		value = value.slice(0, -1);
	}
	return value;
};

const count = (text: string, char: string): number =>
	text.split(char).length - 1;

const stripFences = (markdown: string): string => {
	let inFence = false;
	const kept: string[] = [];
	for (const line of markdown.split('\n')) {
		const trimmed = line.trimStart();
		if (trimmed.startsWith('```') || trimmed.startsWith('~~~')) {
			inFence = !inFence;
			continue;
		}
		if (!inFence) kept.push(line);
	}
	return kept.join('\n');
};

const scanText = (markdown: string, keepPaths: boolean): string =>
	stripFences(markdown).replace(/`([^`\n]*)`/g, (_, code: string) =>
		keepPaths && isAbsolutePath(code.trim()) ? ` ${code.trim()} ` : ' ',
	);

const scanLinks = (markdown: string): string[] =>
	Array.from(scanText(markdown, false).matchAll(LINK_TOKEN))
		.map((m) => trimLinkTail(m[0]))
		.filter(isWebUrl);

const scanPaths = (markdown: string): string[] =>
	findPathSpans(scanText(markdown, true)).map((s) => s.value);

const unique = (values: string[]): string[] => [...new Set(values)];

export const extractLinks = (markdown: string): string[] =>
	unique(scanLinks(markdown));

export const extractPaths = (markdown: string): string[] =>
	unique(scanPaths(markdown));

export const findLastLink = (messages: OpenMessage[]): LastLink | null => {
	for (let i = messages.length - 1; i >= 0; i--) {
		const links = scanLinks(messages[i].body);
		if (links.length)
			return { messageId: messages[i].id, url: links[links.length - 1] };
	}
	return null;
};

export const findLastPath = (messages: OpenMessage[]): LastPath | null => {
	for (let i = messages.length - 1; i >= 0; i--) {
		const paths = scanPaths(messages[i].body);
		if (paths.length)
			return {
				messageId: messages[i].id,
				value: paths[paths.length - 1],
				roomLocal: messages[i].roomLocal,
			};
	}
	return null;
};

export const openApps = reactive<{ value: OpenApps | null }>({ value: null });

let pendingApps: Promise<OpenApps | null> | null = null;

export const loadOpenApps = (force = false): Promise<OpenApps | null> => {
	if (!force && pendingApps) return pendingApps;
	pendingApps = managerOpenApps()
		.then((apps) => {
			openApps.value = apps;
			return apps;
		})
		.catch(() => {
			openApps.value = null;
			return null;
		});
	return pendingApps;
};

export const openInMenu = reactive<{
	open: boolean;
	target: OpenInTarget | null;
	anchor: HTMLElement | null;
}>({ open: false, target: null, anchor: null });

export const showOpenInMenu = (
	anchor: HTMLElement,
	target: OpenInTarget,
): void => {
	if (openInMenu.open && openInMenu.anchor === anchor) {
		closeOpenInMenu();
		return;
	}
	openInMenu.target = target;
	openInMenu.anchor = anchor;
	openInMenu.open = true;
};

export const closeOpenInMenu = (): void => {
	openInMenu.open = false;
	openInMenu.target = null;
	openInMenu.anchor = null;
};

const scopeAllows = (scope: OpenInScope, kind: string): boolean =>
	kind === 'link' ? scope.links : kind === 'path' ? scope.paths : false;

export const handleOpenInClick = (
	event: MouseEvent,
	scope: OpenInScope,
): boolean => {
	const target = event.target;
	if (!(target instanceof Element)) return false;
	const btn = target.closest<HTMLElement>('.open-in-btn');
	if (!btn) return false;
	event.preventDefault();
	event.stopPropagation();
	const kind = btn.dataset.openKind ?? '';
	const value = btn.dataset.openValue ?? '';
	if (!scopeAllows(scope, kind)) return true;
	if (kind === 'link' && isWebUrl(value))
		showOpenInMenu(btn, { kind: 'link', value });
	if (kind === 'path' && isAbsolutePath(value))
		showOpenInMenu(btn, { kind: 'path', value });
	return true;
};

export const handleOpenInContextMenu = (
	event: MouseEvent,
	scope: OpenInScope,
): boolean => {
	const target = event.target;
	if (!(target instanceof Element)) return false;
	const pathEl = target.closest<HTMLElement>('[data-open-path]');
	if (pathEl) {
		const value = pathEl.dataset.openPath ?? '';
		if (!scope.paths || !isAbsolutePath(value)) return false;
		const btn = pathEl.nextElementSibling;
		const anchor =
			btn instanceof HTMLElement && btn.classList.contains('open-in-btn')
				? btn
				: pathEl;
		event.preventDefault();
		event.stopPropagation();
		showOpenInMenu(anchor, { kind: 'path', value });
		return true;
	}
	const link = target.closest<HTMLAnchorElement>('a[href]');
	if (!link || !scope.links) return false;
	const href = (link.getAttribute('href') ?? '').trim();
	if (!isWebUrl(href)) return false;
	event.preventDefault();
	event.stopPropagation();
	showOpenInMenu(link, { kind: 'link', value: href });
	return true;
};

export type OpenInAppCommand = Extract<
	VoiceCommand,
	{ kind: 'open-link' | 'open-path' }
>;

export type OpenInAppApp = OpenBrowserId | OpenEditorId | 'finder' | null;

export type ResolvedOpenTarget =
	| { ok: true; kind: 'link' | 'path'; value: string; label: string }
	| { ok: false; error: string };

export interface OpenTargetInput {
	messages: OpenMessage[];
	expandedId: string | null;
	apps: OpenApps | null;
}

const resolveLink = (
	cmd: Extract<OpenInAppCommand, { kind: 'open-link' }>,
	input: OpenTargetInput,
): ResolvedOpenTarget => {
	const apps = input.apps;
	if (cmd.unknownApp !== undefined) {
		return { ok: false, error: `app-not-found:${cmd.unknownApp}` };
	}
	const expanded =
		cmd.scope === 'this' && input.expandedId
			? input.messages.filter((m) => m.id === input.expandedId)
			: [];
	const last = findLastLink(input.messages);
	const hit =
		(cmd.scope === 'this' ? findLastLink(expanded) : null) ??
		(cmd.which === 'previous' && last
			? findLastLink(input.messages.filter((m) => m.id !== last.messageId))
			: last);
	if (!hit) return { ok: false, error: 'no-link' };
	if (cmd.app !== null && !apps?.browsers.some((b) => b.id === cmd.app)) {
		return { ok: false, error: `app-not-found:${cmd.app}` };
	}
	return {
		ok: true,
		kind: 'link',
		value: hit.url,
		label: new URL(hit.url).host,
	};
};

const resolvePath = (
	cmd: Extract<OpenInAppCommand, { kind: 'open-path' }>,
	input: OpenTargetInput,
): ResolvedOpenTarget => {
	if (cmd.unknownApp !== undefined) {
		return { ok: false, error: `app-not-found:${cmd.unknownApp}` };
	}
	const expanded = input.expandedId
		? input.messages.filter((m) => m.id === input.expandedId)
		: [];
	const hit =
		(cmd.scope === 'this' ? findLastPath(expanded) : null) ??
		findLastPath(input.messages);
	if (!hit) return { ok: false, error: 'no-path' };
	if (!hit.roomLocal) return { ok: false, error: 'remote-path' };
	const installed =
		cmd.app === 'finder'
			? input.apps?.finder === true
			: (input.apps?.editors.some((e) => e.id === cmd.app) ?? false);
	if (!installed) return { ok: false, error: `app-not-found:${cmd.app}` };
	return { ok: true, kind: 'path', value: hit.value, label: hit.value };
};

export const resolveOpenTarget = (
	cmd: OpenInAppCommand,
	input: OpenTargetInput,
): ResolvedOpenTarget => {
	if (!input.apps?.supported) return { ok: false, error: 'open-unavailable' };
	return cmd.kind === 'open-link'
		? resolveLink(cmd, input)
		: resolvePath(cmd, input);
};
