/** @jest-environment jsdom */
import { webcrypto } from 'crypto';
import { TextEncoder } from 'util';
import {
	extractDroppedFiles,
	formatAttachmentRefToken,
	hasDraggedFiles,
	highlightAttachmentRefs,
	insertReferenceAtCursor,
	isImageAttachment,
	numberAttachments,
	rewriteRefsOnAttachmentRemoval,
} from '../attachmentChips';
import { attachFilesToStore } from '../clipboard';
import { addLinkCopyButtons, renderBody } from '../format';
import { createManagerStore, MAX_FILE_BYTES, type ManagerApi } from '../store';
import {
	roomKey,
	type Attachment,
	type ChatMessage,
	type RoomInfo,
	type RoomRef,
	type SendParams,
} from '../types';

const PNG_BYTES = new Uint8Array([
	0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d,
]);
const TEXT_BYTES = new TextEncoder().encode('hello log line\n');

if (typeof globalThis.TextEncoder === 'undefined') {
	Object.defineProperty(globalThis, 'TextEncoder', {
		value: TextEncoder,
		configurable: true,
	});
}
if (typeof globalThis.crypto?.subtle === 'undefined') {
	Object.defineProperty(globalThis, 'crypto', {
		value: webcrypto,
		configurable: true,
	});
}
if (
	typeof Blob !== 'undefined' &&
	typeof Blob.prototype.arrayBuffer !== 'function'
) {
	Object.defineProperty(Blob.prototype, 'arrayBuffer', {
		value: function (this: Blob): Promise<ArrayBuffer> {
			return new Promise((resolve, reject) => {
				const reader = new FileReader();
				reader.onload = () => resolve(reader.result as ArrayBuffer);
				reader.onerror = () => reject(reader.error);
				reader.readAsArrayBuffer(this);
			});
		},
		configurable: true,
	});
}

const makeTestFile = (bytes: Uint8Array, name: string, type: string): File => {
	const file = new File([bytes], name, { type });
	Object.defineProperty(file, 'arrayBuffer', {
		value: async () =>
			bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength),
	});
	return file;
};

const ROOM_A: RoomRef = { kind: 'manager', machine: 'mac' };
const KEY_A = roomKey(ROOM_A);

const fakeDropTransfer = (opts: {
	items?: Array<{
		kind: 'file' | 'string';
		type: string;
		file?: File | null;
		isDirectory?: boolean;
	}>;
	files?: File[];
	types?: string[];
}): DataTransfer =>
	({
		types:
			opts.types ??
			(opts.files?.length || opts.items?.some((i) => i.kind === 'file')
				? ['Files']
				: []),
		items: opts.items?.map((item) => ({
			kind: item.kind,
			type: item.type,
			getAsFile: () => (item.kind === 'file' ? (item.file ?? null) : null),
			webkitGetAsEntry: () =>
				item.isDirectory !== undefined
					? { isDirectory: item.isDirectory }
					: null,
		})),
		files: opts.files ?? [],
	}) as unknown as DataTransfer;

const setupStore = () => {
	const rooms: RoomInfo[] = [{ room: ROOM_A, title: 'Manager', local: true }];
	const send = jest.fn(async (p: SendParams): Promise<ChatMessage> => ({
		v: 1,
		id: p.id ?? 'm1',
		room: p.room,
		author: { kind: 'owner', id: 'owner' },
		ts_ms: p.ts_ms ?? 1,
		kind: 'text',
		body_md: p.body_md,
		attachments: p.attachments,
	}));
	const api: ManagerApi = {
		rooms: jest.fn(async () => rooms),
		history: jest.fn(async () => []),
		send,
		commands: jest.fn(async () => []),
		search: jest.fn(async () => []),
		queued: jest.fn(async () => []),
		cancel: jest.fn(async () => true),
		agentModels: jest.fn(async () => []),
		audit: jest.fn(async () => []),
		spawn: jest.fn(async () => undefined),
		switchAgent: jest.fn(async () => ({ new_session: { id: 's2' } })),
		stop: jest.fn(async () => ({ exited: true })),
		remove: jest.fn(async () => undefined),
		onMessage: jest.fn(async () => () => {}),
		onActivity: jest.fn(async () => () => {}),
		caps: jest.fn(async () => ['chat.v1', 'chat.blob.v1']),
		putBlob: jest.fn(async () => undefined),
	};
	return { store: createManagerStore(api), send };
};

describe('any-file drag & drop helpers', () => {
	it('detects dragged files vs plain text drags', () => {
		expect(hasDraggedFiles(null)).toBe(false);
		expect(
			hasDraggedFiles(
				fakeDropTransfer({
					types: ['text/plain'],
					items: [{ kind: 'string', type: 'text/plain' }],
				}),
			),
		).toBe(false);
		expect(
			hasDraggedFiles(
				fakeDropTransfer({
					files: [new File([TEXT_BYTES], 'app.log', { type: 'text/plain' })],
				}),
			),
		).toBe(true);
	});

	it('extracts any file type from DataTransfer without image-only filtering', () => {
		const files = [
			new File([TEXT_BYTES], 'app.log', { type: '' }),
			new File([TEXT_BYTES], 'notes.md', { type: 'text/markdown' }),
			new File([TEXT_BYTES], 'data.json', { type: 'application/json' }),
			new File([TEXT_BYTES], 'report.pdf', { type: 'application/pdf' }),
			new File([TEXT_BYTES], 'table.csv', { type: 'text/csv' }),
			new File([TEXT_BYTES], 'archive.zip', { type: 'application/zip' }),
			new File([PNG_BYTES], 'shot.png', { type: 'image/png' }),
		];
		const dt = fakeDropTransfer({
			items: files.map((file) => ({
				kind: 'file' as const,
				type: file.type,
				file,
				isDirectory: false,
			})),
			files,
		});
		const res = extractDroppedFiles(dt);
		expect(res.skippedDirectories).toBe(0);
		expect(res.files.map((f) => f.name)).toEqual([
			'app.log',
			'notes.md',
			'data.json',
			'report.pdf',
			'table.csv',
			'archive.zip',
			'shot.png',
		]);
	});

	it('skips dropped directories and counts them cleanly', () => {
		const logFile = new File([TEXT_BYTES], 'server.log', {
			type: 'text/plain',
		});
		const dt = fakeDropTransfer({
			items: [
				{ kind: 'file', type: '', file: null, isDirectory: true },
				{ kind: 'file', type: 'text/plain', file: logFile, isDirectory: false },
			],
		});
		const res = extractDroppedFiles(dt);
		expect(res.skippedDirectories).toBe(1);
		expect(res.files).toEqual([logFile]);
	});

	it('falls back to dataTransfer.files when items is empty', () => {
		const csv = new File([TEXT_BYTES], 'metrics.csv', { type: 'text/csv' });
		const dt = fakeDropTransfer({ files: [csv] });
		expect(extractDroppedFiles(dt)).toEqual({
			files: [csv],
			skippedDirectories: 0,
		});
	});

	it('attaches arbitrary file types to store and rejects empty or oversized files', async () => {
		const { store } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		const logFile = makeTestFile(TEXT_BYTES, 'app.log', '');
		const jsonFile = makeTestFile(
			TEXT_BYTES,
			'config.json',
			'application/json',
		);
		const imgFile = makeTestFile(PNG_BYTES, 'screen.png', 'image/png');
		await attachFilesToStore(store, [logFile, jsonFile, imgFile]);

		expect(store.error).toBeNull();
		expect(store.draft.attachments.map((a) => a.name)).toEqual([
			'app.log',
			'config.json',
			'screen.png',
		]);

		const emptyFile = makeTestFile(new Uint8Array(), 'empty.txt', 'text/plain');
		await attachFilesToStore(store, [emptyFile]);
		expect(store.error).toContain('empty.txt is empty');

		const oversized = makeTestFile(TEXT_BYTES, 'huge.zip', 'application/zip');
		Object.defineProperty(oversized, 'size', { value: MAX_FILE_BYTES + 1 });
		await attachFilesToStore(store, [oversized]);
		expect(store.error).toContain('huge.zip is larger than 25 MiB');
	});
});

describe('numbered attachment chips & inline references', () => {
	const sampleAttachments: Attachment[] = [
		{ name: 'screen.png', mime: 'image/png', size: 2048, sha256: 'sha-img-1' },
		{ name: 'app.log', mime: 'text/plain', size: 1536, sha256: 'sha-file-1' },
		{
			name: 'diagram.webp',
			mime: 'image/webp',
			size: 4096,
			sha256: 'sha-img-2',
		},
		{
			name: 'config.json',
			mime: 'application/json',
			size: 512,
			sha256: 'sha-file-2',
		},
	];

	it('numbers images and files independently with canonical tokens', () => {
		const numbered = numberAttachments(sampleAttachments);
		expect(
			numbered.map((item) => ({
				kind: item.kind,
				number: item.number,
				token: item.token,
			})),
		).toEqual([
			{ kind: 'image', number: 1, token: '[Image #1]' },
			{ kind: 'file', number: 1, token: '[File #1: app.log]' },
			{ kind: 'image', number: 2, token: '[Image #2]' },
			{ kind: 'file', number: 2, token: '[File #2: config.json]' },
		]);
	});

	it('classifies image vs non-image deterministically by MIME across composer and sent messages', () => {
		const generic: Attachment = {
			name: 'blob',
			mime: 'application/octet-stream',
			size: 100,
			sha256: 'sha-p',
		};
		const png: Attachment = {
			name: 'shot.png',
			mime: 'IMAGE/PNG',
			size: 100,
			sha256: 'sha-i',
		};
		expect(isImageAttachment(generic)).toBe(false);
		expect(isImageAttachment(png)).toBe(true);
	});

	it('rewrites inline references when an earlier attachment is removed', () => {
		expect(
			rewriteRefsOnAttachmentRemoval(
				'Compare [Image #1] and [Image #2] with [File #1: app.log] and [File #2: config.json]',
				sampleAttachments,
				0,
			),
		).toBe(
			'Compare and [Image #1] with [File #1: app.log] and [File #2: config.json]',
		);
		expect(
			rewriteRefsOnAttachmentRemoval(
				'See [File #1: app.log], then [File #2: config.json] and [Image #1].',
				sampleAttachments,
				1,
			),
		).toBe('See, then [File #1: config.json] and [Image #1].');
		expect(
			rewriteRefsOnAttachmentRemoval('No refs here', sampleAttachments, 0),
		).toBe('No refs here');

		const withCodeAndIndent = [
			'    indented  code [Image #1] and [Image #2]',
			'',
			'Check [Image #1], literal [Image #9], `multi\n[Image #1]` and [Image #2]',
			'```md',
			'keep  spaces and [Image #1] and [Image #2]',
			'````',
			'After 4-tick closer: [Image #2]',
		].join('\n');
		expect(
			rewriteRefsOnAttachmentRemoval(withCodeAndIndent, sampleAttachments, 0),
		).toBe(
			[
				'    indented  code [Image #1] and [Image #2]',
				'',
				'Check, literal [Image #9], `multi\n[Image #1]` and [Image #1]',
				'```md',
				'keep  spaces and [Image #1] and [Image #2]',
				'````',
				'After 4-tick closer: [Image #1]',
			].join('\n'),
		);
	});

	it('sanitizes markdown metacharacters in file reference tokens so renderBody preserves chip highlighting', () => {
		expect(formatAttachmentRefToken('file', 1, 'bad]name\n.log')).toBe(
			'[File #1: badname.log]',
		);
		expect(formatAttachmentRefToken('file', 2, '   ')).toBe('[File #2]');

		const trickyAttachment: Attachment = {
			name: '`trace`_a*b*<img src=x>.log',
			mime: 'text/plain',
			size: 128,
			sha256: 'sha-tricky',
		};
		const token = formatAttachmentRefToken('file', 1, trickyAttachment.name);
		expect(token).toBe('[File #1: traceabimg src=x.log]');

		const html = highlightAttachmentRefs(
			renderBody(`Inspect ${token} please`),
			[trickyAttachment],
		);
		const tpl = document.createElement('template');
		tpl.innerHTML = html;
		expect(tpl.content.querySelector('img')).toBeNull();
		expect(tpl.content.querySelector('code')).toBeNull();
		const chips = tpl.content.querySelectorAll('.att-ref-chip');
		expect(chips).toHaveLength(1);
		expect(chips[0].textContent).toBe(token);
		expect(chips[0].getAttribute('title')).toBe(trickyAttachment.name);
	});

	it('inserts inline references at cursor with clean spacing', () => {
		expect(insertReferenceAtCursor('', 0, 0, '[Image #1]')).toEqual({
			value: '[Image #1] ',
			cursor: 11,
		});
		expect(insertReferenceAtCursor('Compare', 7, 7, '[Image #1]')).toEqual({
			value: 'Compare [Image #1] ',
			cursor: 19,
		});
		expect(
			insertReferenceAtCursor('Seeand fix', 3, 3, '[File #1: app.log]'),
		).toEqual({
			value: 'See [File #1: app.log] and fix',
			cursor: 23,
		});
		expect(insertReferenceAtCursor('Check .', 6, 6, '[Image #2]')).toEqual({
			value: 'Check [Image #2].',
			cursor: 16,
		});
		expect(
			insertReferenceAtCursor('Replace THIS now', 8, 12, '[Image #1]'),
		).toEqual({
			value: 'Replace [Image #1] now',
			cursor: 18,
		});
	});

	it('highlights matching [Image #N] and [File #N...] references safely without raw HTML injection', () => {
		const html = renderBody(
			'Compare [Image #1] with [File #1: app.log] and ignore [Image #9] or `[Image #1]`',
		);
		const out = highlightAttachmentRefs(html, sampleAttachments);
		const tpl = document.createElement('template');
		tpl.innerHTML = out;

		const chips = Array.from(tpl.content.querySelectorAll('.att-ref-chip'));
		expect(chips).toHaveLength(2);
		expect(chips[0].textContent).toBe('[Image #1]');
		expect(chips[0].getAttribute('data-att-ref')).toBe('image-1');
		expect(chips[0].getAttribute('title')).toBe('screen.png');
		expect(chips[1].textContent).toBe('[File #1: app.log]');
		expect(chips[1].getAttribute('data-att-ref')).toBe('file-1');
		expect(chips[1].getAttribute('title')).toBe('app.log');

		const code = tpl.content.querySelector('code');
		expect(code?.textContent).toBe('[Image #1]');
		expect(code?.querySelector('.att-ref-chip')).toBeNull();
		expect(tpl.content.textContent).toContain('[Image #9]');
	});

	it('strips forged reference chips even when message has no attachments and resists XSS payloads', () => {
		const plain = '<p>Look at [Image #1]</p>';
		expect(highlightAttachmentRefs(plain, [])).toBe(plain);

		const forgedNoAttachments = highlightAttachmentRefs(
			'<p><span class="att-ref-chip" data-att-ref="image-1">[Image #1]</span></p>',
			[],
		);
		const forgedTpl = document.createElement('template');
		forgedTpl.innerHTML = forgedNoAttachments;
		expect(forgedTpl.content.querySelector('.att-ref-chip')).toBeNull();
		expect(forgedTpl.content.querySelector('[data-att-ref]')).toBeNull();
		expect(forgedTpl.content.textContent).toBe('[Image #1]');

		const xssAttachment: Attachment = {
			name: '<img src=x onerror=alert(1)>.log',
			mime: 'text/plain',
			size: 42,
			sha256: 'sha-xss',
		};
		const rendered = highlightAttachmentRefs(
			'<p><span class="att-ref-chip" data-att-ref="forged">forged</span> [File #1: &lt;img src=x onerror=alert(1)&gt;.log]</p>',
			[xssAttachment],
		);
		const tpl = document.createElement('template');
		tpl.innerHTML = rendered;
		expect(tpl.content.querySelector('img')).toBeNull();
		const chips = tpl.content.querySelectorAll('.att-ref-chip');
		expect(chips).toHaveLength(1);
		expect(chips[0].getAttribute('data-att-ref')).toBe('file-1');
		expect(chips[0].textContent).toBe(
			'[File #1: <img src=x onerror=alert(1)>.log]',
		);
	});
});

describe('end-to-end attachment numbering & bubble HTML pipeline', () => {
	it('preserves inline reference chips alongside link copy buttons in MessageBubble HTML pipeline', () => {
		const attachments: Attachment[] = [
			{ name: 'shot.png', mime: 'image/png', size: 2048, sha256: 'sha-1' },
			{ name: 'error.log', mime: 'text/plain', size: 512, sha256: 'sha-2' },
		];
		const md =
			'Check [Image #1], [File #1: error.log], and https://example.com/docs';
		const rendered = highlightAttachmentRefs(
			addLinkCopyButtons(renderBody(md), { copy: 'Copy', copied: 'Copied' }),
			attachments,
		);
		const tpl = document.createElement('template');
		tpl.innerHTML = rendered;

		const refChips = Array.from(tpl.content.querySelectorAll('.att-ref-chip'));
		expect(refChips.map((el) => el.textContent)).toEqual([
			'[Image #1]',
			'[File #1: error.log]',
		]);
		expect(refChips.map((el) => el.getAttribute('data-att-ref'))).toEqual([
			'image-1',
			'file-1',
		]);
		expect(
			tpl.content.querySelector('a[href="https://example.com/docs"]'),
		).not.toBeNull();
	});

	it('sends mixed dropped files through store and preserves attachments on the sent message', async () => {
		const { store, send } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		const logFile = makeTestFile(TEXT_BYTES, 'trace.log', 'text/plain');
		const imgFile = makeTestFile(PNG_BYTES, 'ui.png', 'image/png');
		await attachFilesToStore(store, [imgFile, logFile]);

		const numbered = numberAttachments(store.draft.attachments);
		expect(numbered.map((n) => n.token)).toEqual([
			'[Image #1]',
			'[File #1: trace.log]',
		]);

		const edit = insertReferenceAtCursor('Compare', 7, 7, numbered[0].token);
		const edit2 = insertReferenceAtCursor(
			edit.value,
			edit.cursor,
			edit.cursor,
			numbered[1].token,
		);
		store.draft.text = edit2.value;

		await store.send();
		expect(send).toHaveBeenCalledTimes(1);
		expect(send.mock.calls[0][0].body_md.trim()).toBe(
			'Compare [Image #1] [File #1: trace.log]',
		);
		expect(
			send.mock.calls[0][0].attachments?.map((a: Attachment) => a.name),
		).toEqual(['ui.png', 'trace.log']);
	});
});
