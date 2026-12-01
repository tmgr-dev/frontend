import {
	attachFilesToStore,
	clipboardFiles,
	normalizeAttachmentName,
	prepareAttachmentFile,
	sniffRasterImageMime,
	type PreparedAttachment,
} from '../clipboard';
import {
	createManagerStore,
	MAX_FILE_BYTES,
	type FileLike,
	type ManagerApi,
} from '../store';
import { MAX_ATTACHMENTS, type RoomRef, type SendParams } from '../types';

const PNG_BYTES = new Uint8Array([
	0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d,
]);
const JPEG_BYTES = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10]);
const GIF_BYTES = new Uint8Array([0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01]);
const WEBP_BYTES = new Uint8Array([
	0x52, 0x49, 0x46, 0x46, 0x10, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50,
]);
const BMP_BYTES = new Uint8Array([0x42, 0x4d, 0x36, 0x00, 0x00, 0x00]);
const AVIF_BYTES = new Uint8Array([
	0x00, 0x00, 0x00, 0x1c, 0x66, 0x74, 0x79, 0x70, 0x61, 0x76, 0x69, 0x66,
]);
const SVG_BYTES = new TextEncoder().encode(
	'<svg xmlns="http://www.w3.org/2000/svg"></svg>',
);
const TEXT_BYTES = new TextEncoder().encode('hello world');

const fakeTransfer = (opts: {
	items?: Array<{ kind: 'file' | 'string'; type: string; file?: File | null }>;
	files?: File[];
	data?: Record<string, string>;
}): DataTransfer =>
	({
		items: opts.items?.map((i) => ({
			kind: i.kind,
			type: i.type,
			getAsFile: () => (i.kind === 'file' ? (i.file ?? null) : null),
		})),
		files: opts.files ?? [],
		getData: (type: string) => opts.data?.[type] ?? '',
	}) as unknown as DataTransfer;

describe('clipboardFiles', () => {
	it('returns empty array for plain text paste', () => {
		const dt = fakeTransfer({
			items: [{ kind: 'string', type: 'text/plain' }],
			data: { 'text/plain': 'just some text' },
		});
		expect(clipboardFiles(dt)).toEqual([]);
	});

	it('extracts pasted image from items without duplicating from files', () => {
		const img = new File([PNG_BYTES], 'image.png', { type: 'image/png' });
		const dt = fakeTransfer({
			items: [{ kind: 'file', type: 'image/png', file: img }],
			files: [img],
		});
		expect(clipboardFiles(dt)).toEqual([img]);
	});

	it('falls back to clipboardData.files when items is absent', () => {
		const pdf = new File([TEXT_BYTES], 'report.pdf', {
			type: 'application/pdf',
		});
		const dt = fakeTransfer({ files: [pdf] });
		expect(clipboardFiles(dt)).toEqual([pdf]);
	});

	it('extracts Finder-copied file even when text/plain holds its filename', () => {
		const pdf = new File([TEXT_BYTES], 'report.pdf', {
			type: 'application/pdf',
		});
		const dt = fakeTransfer({
			items: [
				{ kind: 'string', type: 'text/plain' },
				{ kind: 'file', type: 'application/pdf', file: pdf },
			],
			files: [pdf],
			data: { 'text/plain': 'report.pdf' },
		});
		expect(clipboardFiles(dt)).toEqual([pdf]);
	});

	it('extracts bare copied image with image-only HTML', () => {
		const img = new File([PNG_BYTES], 'image.png', { type: 'image/png' });
		const dt = fakeTransfer({
			items: [
				{ kind: 'string', type: 'text/html' },
				{ kind: 'file', type: 'image/png', file: img },
			],
			data: { 'text/html': '<img src="https://example.com/a.png">' },
		});
		expect(clipboardFiles(dt)).toEqual([img]);
	});

	it('ignores fallback image snapshot when pasting rich text with text content', () => {
		const img = new File([PNG_BYTES], 'image.png', { type: 'image/png' });
		const dt = fakeTransfer({
			items: [
				{ kind: 'string', type: 'text/plain' },
				{ kind: 'string', type: 'text/html' },
				{ kind: 'file', type: 'image/png', file: img },
			],
			data: {
				'text/plain': 'Cell A1\tCell B1',
				'text/html': '<table><tr><td>Cell A1</td><td>Cell B1</td></tr></table>',
			},
		});
		expect(clipboardFiles(dt)).toEqual([]);
	});
});

describe('sniffRasterImageMime', () => {
	it.each([
		['png', PNG_BYTES, 'image/png'],
		['jpeg', JPEG_BYTES, 'image/jpeg'],
		['gif', GIF_BYTES, 'image/gif'],
		['webp', WEBP_BYTES, 'image/webp'],
		['bmp', BMP_BYTES, 'image/bmp'],
		['avif', AVIF_BYTES, 'image/avif'],
	])('detects %s magic bytes', (_label, bytes, expected) => {
		expect(sniffRasterImageMime(bytes)).toBe(expected);
	});

	it('returns null for SVG and plain text', () => {
		expect(sniffRasterImageMime(SVG_BYTES)).toBeNull();
		expect(sniffRasterImageMime(TEXT_BYTES)).toBeNull();
		expect(sniffRasterImageMime(new Uint8Array())).toBeNull();
	});
});

describe('normalizeAttachmentName', () => {
	const fixedDate = new Date(Date.UTC(2026, 4, 10, 12, 30, 45));

	it('renames generic clipboard screenshot names with timestamp', () => {
		expect(
			normalizeAttachmentName('image.png', 'image/png', true, fixedDate, 0),
		).toBe('screenshot-2026-05-10-123045.png');
		expect(
			normalizeAttachmentName('image.png', 'image/png', true, fixedDate, 1),
		).toBe('screenshot-2026-05-10-123045-2.png');
	});

	it('preserves meaningful filenames from Finder or file picker', () => {
		expect(
			normalizeAttachmentName('architecture.png', 'image/png', true, fixedDate),
		).toBe('architecture.png');
		expect(
			normalizeAttachmentName('image.png', 'image/png', false, fixedDate),
		).toBe('image.png');
	});

	it('strips path separators, control/bidi characters, dot names, and Windows-reserved names', () => {
		expect(
			normalizeAttachmentName('../secret/\x00notes.txt', 'text/plain', false),
		).toBe('notes.txt');
		expect(
			normalizeAttachmentName('a\u202Eb\u061C\u0085.txt', 'text/plain', false),
		).toBe('ab.txt');
		expect(normalizeAttachmentName('.', 'text/plain', false)).toBe('file');
		expect(normalizeAttachmentName('..', 'text/plain', true)).toBe(
			'pasted-file',
		);
		expect(normalizeAttachmentName('CON.txt', 'text/plain', false)).toBe(
			'file-CON.txt',
		);
		expect(normalizeAttachmentName('nul', 'text/plain', false)).toBe(
			'file-nul',
		);
	});
});

describe('prepareAttachmentFile', () => {
	it('prepares a pasted PNG with inferred raster previewable flag and sha256', async () => {
		const file = new File([PNG_BYTES], 'image.png', { type: '' });
		const res = await prepareAttachmentFile(file, {
			fromClipboard: true,
			at: new Date(Date.UTC(2026, 4, 10, 12, 30, 45)),
		});
		expect(res.ok).toBe(true);
		if (!res.ok) return;
		expect(res.file.name).toBe('screenshot-2026-05-10-123045.png');
		expect(res.file.type).toBe('image/png');
		expect(res.file.blob?.type).toBe('image/png');
		expect(res.file.size).toBe(PNG_BYTES.byteLength);
		expect(res.file.sha256).toMatch(/^[0-9a-f]{64}$/);
		expect(res.file.previewable).toBe(true);
	});

	it('reconciles MIME mismatches in both directions using verified magic bytes', async () => {
		const svg = new File([SVG_BYTES], 'vector.svg', { type: 'image/svg+xml' });
		const spoof = new File([TEXT_BYTES], 'fake.png', { type: 'image/png' });
		const mislabeledPng = new File([PNG_BYTES], 'real.png', {
			type: 'text/plain',
		});
		const r1 = await prepareAttachmentFile(svg);
		const r2 = await prepareAttachmentFile(spoof);
		const r3 = await prepareAttachmentFile(mislabeledPng);
		expect(r1.ok && r1.file.previewable).toBe(false);
		expect(r1.ok && r1.file.type).toBe('image/svg+xml');
		expect(r2.ok && r2.file.previewable).toBe(false);
		expect(r2.ok && r2.file.type).toBe('application/octet-stream');
		expect(r3.ok && r3.file.previewable).toBe(true);
		expect(r3.ok && r3.file.type).toBe('image/png');
		expect(r3.ok && r3.file.blob?.type).toBe('image/png');
	});

	it('catches read and hash failures per file without rejecting', async () => {
		const unreadable = {
			name: 'revoked.png',
			type: 'image/png',
			size: 16,
			arrayBuffer: jest.fn(async () => {
				throw new Error('NotReadableError');
			}),
		} as unknown as File;
		const res = await prepareAttachmentFile(unreadable);
		expect(res).toEqual({ ok: false, error: 'Could not read revoked.png' });

		const digestSpy = jest
			.spyOn(crypto.subtle, 'digest')
			.mockRejectedValueOnce(new Error('digest failed'));
		try {
			const resHash = await prepareAttachmentFile(
				new File([PNG_BYTES], 'shot.png', { type: 'image/png' }),
			);
			expect(resHash).toEqual({ ok: false, error: 'Could not read shot.png' });
		} finally {
			digestSpy.mockRestore();
		}
	});

	it('rejects empty files and files exceeding 25 MiB without reading bytes', async () => {
		const empty = new File([], 'empty.txt', { type: 'text/plain' });
		const rEmpty = await prepareAttachmentFile(empty);
		expect(rEmpty).toEqual({ ok: false, error: 'empty.txt is empty' });

		const arrayBuffer = jest.fn();
		const huge = {
			name: 'huge.bin',
			type: 'application/octet-stream',
			size: MAX_FILE_BYTES + 1,
			arrayBuffer,
		} as unknown as File;
		const rHuge = await prepareAttachmentFile(huge);
		expect(rHuge).toEqual({
			ok: false,
			error: 'huge.bin is larger than 25 MiB',
		});
		expect(arrayBuffer).not.toHaveBeenCalled();
	});
});

describe('attachFilesToStore', () => {
	it('drops prepared files when active room or draft epoch changes during async preparation', async () => {
		let resolvePrepare!: (res: PreparedAttachment) => void;
		const prepare = jest.fn(
			() =>
				new Promise<PreparedAttachment>((res) => {
					resolvePrepare = res;
				}),
		);
		const added: FileLike[] = [];
		const target = {
			activeKey: 'manager:mac',
			draftEpoch: 1,
			draft: { attachments: [] as FileLike[] },
			error: null as string | null,
			addAttachment: (f: FileLike) => {
				added.push(f);
				target.draft.attachments.push(f);
			},
		};
		const img = new File([PNG_BYTES], 'shot.png', { type: 'image/png' });
		const task = attachFilesToStore(target, [img], true, prepare);
		target.activeKey = 'session:mac:s2';
		target.draftEpoch = 2;
		resolvePrepare({
			ok: true,
			file: {
				name: 'shot.png',
				type: 'image/png',
				size: PNG_BYTES.byteLength,
				sha256: 'sha1',
				blob: new Blob([PNG_BYTES], { type: 'image/png' }),
				previewable: true,
			},
		});
		await task;
		expect(added).toEqual([]);
	});

	it('caps overlapping concurrent batches atomically at MAX_ATTACHMENTS on real store', async () => {
		const room: RoomRef = { kind: 'manager', machine: 'mac' };
		const api: ManagerApi = {
			rooms: jest.fn(async () => [{ room, title: 'Manager' }]),
			history: jest.fn(async () => []),
			send: jest.fn(async (p: SendParams) => ({
				v: 1 as const,
				id: p.id ?? 'm1',
				room: p.room,
				author: { kind: 'owner' as const, id: 'owner' },
				ts_ms: p.ts_ms ?? 1,
				kind: 'text',
				body_md: p.body_md,
				attachments: p.attachments,
			})),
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
		const store = createManagerStore(api);
		await store.init();
		await store.select('manager:mac');

		const makeBatch = (prefix: string, count: number) =>
			Array.from(
				{ length: count },
				(_, i) =>
					new File(
						[new TextEncoder().encode(`${prefix}-${i}`)],
						`${prefix}-${i}.txt`,
						{
							type: 'text/plain',
						},
					),
			);
		await Promise.all([
			attachFilesToStore(store, makeBatch('a', 10), true),
			attachFilesToStore(store, makeBatch('b', 10), true),
		]);
		expect(store.draft.attachments).toHaveLength(MAX_ATTACHMENTS);
		expect(store.error).toBe(
			`At most ${MAX_ATTACHMENTS} attachments per message`,
		);
	});

	it('continues batch when one file fails to read', async () => {
		const broken = {
			name: 'broken.png',
			type: 'image/png',
			size: 10,
			arrayBuffer: jest.fn(async () => {
				throw new Error('read fail');
			}),
		} as unknown as File;
		const good = new File([PNG_BYTES], 'good.png', { type: 'image/png' });
		const added: FileLike[] = [];
		const target = {
			activeKey: 'manager:mac',
			draftEpoch: 1,
			draft: { attachments: [] as FileLike[] },
			error: null as string | null,
			addAttachment: (f: FileLike) => {
				added.push(f);
				target.draft.attachments.push(f);
			},
		};
		await attachFilesToStore(target, [broken, good], true);
		expect(added).toHaveLength(1);
		expect(added[0].name).toBe('good.png');
	});
});
