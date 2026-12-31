jest.mock('@/plugins/axios', () => ({
	__esModule: true,
	default: {
		get: jest.fn(),
		post: jest.fn(),
		delete: jest.fn(),
	},
}));

jest.mock('@/local/runtime', () => ({
	hasActiveLocalWorkspace: jest.fn(() => false),
	writeLocalFile: jest.fn(),
}));

import { hasActiveLocalWorkspace, writeLocalFile } from '@/local/runtime';
import $axios from '@/plugins/axios';
import {
	DIRECT_PUT_TIMEOUT_MS,
	DIRECT_UPLOAD_BLOCKED_KEY,
	type PresignedUpload,
	type TaskFile,
	uploadTaskFile,
} from '../files';

const ax = $axios as unknown as {
	get: jest.Mock;
	post: jest.Mock;
	delete: jest.Mock;
};
const mockHasLocal = hasActiveLocalWorkspace as jest.Mock;
const mockWriteLocal = writeLocalFile as jest.Mock;

const createMemoryStorage = (): Storage => {
	const map = new Map<string, string>();
	return {
		get length() {
			return map.size;
		},
		clear: () => map.clear(),
		getItem: (key: string) => map.get(key) ?? null,
		key: (index: number) => Array.from(map.keys())[index] ?? null,
		removeItem: (key: string) => {
			map.delete(key);
		},
		setItem: (key: string, value: string) => {
			map.set(key, String(value));
		},
	};
};

const makeFile = (name = 'photo.png', type = 'image/png') =>
	new File(['image-bytes'], name, { type });

const presignedTarget: PresignedUpload = {
	key: 'uploads/42/photo.png',
	upload_url: 'https://s3.example.test/bucket/uploads/42/photo.png?sig=abc',
	method: 'PUT',
	content_type: 'image/png',
	max_bytes: 10_485_760,
};

const attachedFile: TaskFile = {
	id: 99,
	task_id: 42,
	user_id: 1,
	workspace_id: 7,
	name: 'photo.png',
	original_name: 'photo.png',
	file_path: 'uploads/42/photo.png',
	mime_type: 'image/png',
	size: 11,
	created_at: '2026-01-01T00:00:00Z',
};

const originalFetch = globalThis.fetch;
let mockFetch: jest.Mock;
let storage: Storage;

beforeEach(() => {
	jest.clearAllMocks();
	jest.useRealTimers();
	mockHasLocal.mockReturnValue(false);
	mockFetch = jest.fn();
	globalThis.fetch = mockFetch as unknown as typeof fetch;
	storage = createMemoryStorage();
	Object.defineProperty(globalThis, 'sessionStorage', {
		value: storage,
		configurable: true,
		writable: true,
	});
});

afterAll(() => {
	globalThis.fetch = originalFetch;
});

test('uploads directly via presign → PUT → attach on happy path', async () => {
	const file = makeFile();
	ax.post
		.mockResolvedValueOnce({ data: { data: presignedTarget } })
		.mockResolvedValueOnce({ data: { data: attachedFile } });
	mockFetch.mockResolvedValueOnce({ ok: true, status: 200 });

	const result = await uploadTaskFile(42, file);

	expect(result).toEqual(attachedFile);
	expect(ax.post).toHaveBeenNthCalledWith(1, '/files/presign-upload', {
		file_name: 'photo.png',
		content_type: 'image/png',
		size_bytes: file.size,
	});
	expect(mockFetch).toHaveBeenCalledWith(
		presignedTarget.upload_url,
		expect.objectContaining({
			method: 'PUT',
			headers: { 'Content-Type': 'image/png' },
			body: file,
			signal: expect.any(AbortSignal),
		}),
	);
	expect(ax.post).toHaveBeenNthCalledWith(2, '/tasks/42/files', {
		file_name: 'photo.png',
		file_path: presignedTarget.key,
		mime_type: 'image/png',
		size_bytes: file.size,
	});
	expect(storage.getItem(DIRECT_UPLOAD_BLOCKED_KEY)).toBeNull();
});

test('falls back to API proxy on TypeError and caches blocked flag for next upload', async () => {
	const file1 = makeFile('first.png');
	const file2 = makeFile('second.png');

	ax.post
		.mockResolvedValueOnce({ data: { data: presignedTarget } })
		.mockResolvedValueOnce({ data: { data: attachedFile } })
		.mockResolvedValueOnce({
			data: { data: { ...attachedFile, id: 100, name: 'second.png' } },
		});
	mockFetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));

	const firstResult = await uploadTaskFile(42, file1);

	expect(firstResult).toEqual(attachedFile);
	expect(storage.getItem(DIRECT_UPLOAD_BLOCKED_KEY)).toBe('1');
	expect(ax.post).toHaveBeenNthCalledWith(
		2,
		'/tasks/42/files/upload',
		expect.any(FormData),
		{ timeout: 60_000 },
	);
	const form1 = ax.post.mock.calls[1][1] as FormData;
	const uploadedPart1 = form1.get('file') as File;
	expect(uploadedPart1).toBeInstanceOf(File);
	expect(uploadedPart1.name).toBe('first.png');

	const secondResult = await uploadTaskFile(42, file2);

	expect(secondResult.id).toBe(100);
	expect(mockFetch).toHaveBeenCalledTimes(1);
	expect(ax.post).toHaveBeenCalledTimes(3);
	expect(ax.post).toHaveBeenNthCalledWith(
		3,
		'/tasks/42/files/upload',
		expect.any(FormData),
		{ timeout: 60_000 },
	);
});

test('falls back to API proxy when direct PUT times out with AbortError', async () => {
	jest.useFakeTimers();
	const file = makeFile('slow.png');

	ax.post
		.mockResolvedValueOnce({ data: { data: presignedTarget } })
		.mockResolvedValueOnce({ data: { data: attachedFile } });

	mockFetch.mockImplementationOnce(
		(_url: string, init?: { signal?: AbortSignal }) =>
			new Promise((_resolve, reject) => {
				init?.signal?.addEventListener('abort', () => {
					const err = new Error('The operation was aborted.');
					err.name = 'AbortError';
					reject(err);
				});
			}),
	);

	const uploadPromise = uploadTaskFile(42, file);
	await Promise.resolve();
	await jest.advanceTimersByTimeAsync(DIRECT_PUT_TIMEOUT_MS);

	const result = await uploadPromise;

	expect(result).toEqual(attachedFile);
	expect(storage.getItem(DIRECT_UPLOAD_BLOCKED_KEY)).toBe('1');
	expect(ax.post).toHaveBeenNthCalledWith(
		2,
		'/tasks/42/files/upload',
		expect.any(FormData),
		{ timeout: 60_000 },
	);
});

test('does not fall back when presign-upload rejects with 413/415 policy error', async () => {
	const file = makeFile('huge.bin', 'application/octet-stream');
	const policyError = Object.assign(new Error('Payload Too Large'), {
		response: { status: 413 },
	});
	ax.post.mockRejectedValueOnce(policyError);

	await expect(uploadTaskFile(42, file)).rejects.toBe(policyError);
	expect(mockFetch).not.toHaveBeenCalled();
	expect(ax.post).toHaveBeenCalledTimes(1);
	expect(storage.getItem(DIRECT_UPLOAD_BLOCKED_KEY)).toBeNull();
});

test('does not fall back when direct PUT rejects with a 4xx storage error', async () => {
	const file = makeFile('denied.png');
	ax.post.mockResolvedValueOnce({ data: { data: presignedTarget } });
	mockFetch.mockResolvedValueOnce({ ok: false, status: 403 });

	await expect(uploadTaskFile(42, file)).rejects.toThrow(
		'storage responded 403',
	);
	expect(ax.post).toHaveBeenCalledTimes(1);
	expect(storage.getItem(DIRECT_UPLOAD_BLOCKED_KEY)).toBeNull();
});

test('falls back to API proxy on 5xx storage error', async () => {
	const file = makeFile('retry.png');
	ax.post
		.mockResolvedValueOnce({ data: { data: presignedTarget } })
		.mockResolvedValueOnce({ data: { data: attachedFile } });
	mockFetch.mockResolvedValueOnce({ ok: false, status: 502 });

	const result = await uploadTaskFile(42, file);

	expect(result).toEqual(attachedFile);
	expect(storage.getItem(DIRECT_UPLOAD_BLOCKED_KEY)).toBe('1');
	expect(ax.post).toHaveBeenNthCalledWith(
		2,
		'/tasks/42/files/upload',
		expect.any(FormData),
		{ timeout: 60_000 },
	);
});

test('surfaces original storage error when proxy endpoint returns 404 or 405', async () => {
	const file = makeFile('legacy.png');
	const networkError = new TypeError('Failed to fetch');
	const notFoundError = Object.assign(new Error('Not Found'), {
		response: { status: 404 },
	});

	ax.post
		.mockResolvedValueOnce({ data: { data: presignedTarget } })
		.mockRejectedValueOnce(notFoundError);
	mockFetch.mockRejectedValueOnce(networkError);

	await expect(uploadTaskFile(42, file)).rejects.toBe(networkError);
	expect(storage.getItem(DIRECT_UPLOAD_BLOCKED_KEY)).toBeNull();
});

test('keeps local workspace path unchanged even when direct upload flag is set', async () => {
	const file = makeFile('local.png');
	mockHasLocal.mockReturnValue(true);
	storage.setItem(DIRECT_UPLOAD_BLOCKED_KEY, '1');
	ax.post
		.mockResolvedValueOnce({ data: { data: presignedTarget } })
		.mockResolvedValueOnce({ data: { data: attachedFile } });
	mockWriteLocal.mockResolvedValueOnce(undefined);

	const result = await uploadTaskFile(42, file);

	expect(result).toEqual(attachedFile);
	expect(mockWriteLocal).toHaveBeenCalledWith(presignedTarget.key, file);
	expect(mockFetch).not.toHaveBeenCalled();
	expect(ax.post).toHaveBeenNthCalledWith(1, '/files/presign-upload', {
		file_name: 'local.png',
		content_type: 'image/png',
		size_bytes: file.size,
	});
	expect(ax.post).toHaveBeenNthCalledWith(2, '/tasks/42/files', {
		file_name: 'local.png',
		file_path: presignedTarget.key,
		mime_type: 'image/png',
		size_bytes: file.size,
	});
});
