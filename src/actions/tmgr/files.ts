import { hasActiveLocalWorkspace, writeLocalFile } from '@/local/runtime';
import $axios from '@/plugins/axios';
import requestCache from '@/utils/requestCache';
import {
	absoluteLinkUrl,
	createSignedLinkCache,
} from '@/utils/signedFileLinks';
import { withThumbParam } from '@/utils/thumbnailUrl';

export interface TaskFile {
	id: number;
	task_id: number;
	user_id: number | null;
	workspace_id: number | null;
	name: string;
	original_name: string | null;
	file_path: string;
	mime_type: string | null;
	size: number | null;
	created_at: string;
}

export interface PresignedUpload {
	key: string;
	upload_url: string;
	method: string;
	/** The exact type the URL was signed for; the PUT must send this, not the browser's guess. */
	content_type: string;
	max_bytes: number;
}

export const getTaskFiles = async (taskId: number): Promise<TaskFile[]> => {
	const {
		data: { data },
	} = await $axios.get(`/tasks/${taskId}/files`);

	return data;
};

export const presignUpload = async (
	file: File,
	workspaceId?: number,
): Promise<PresignedUpload> => {
	const {
		data: { data },
	} = await $axios.post('/files/presign-upload', {
		file_name: file.name,
		content_type: file.type,
		size_bytes: file.size,
		...(workspaceId !== undefined ? { workspace_id: workspaceId } : {}),
	});

	return data;
};

export const DIRECT_PUT_TIMEOUT_MS = 8_000;
export const DIRECT_UPLOAD_BLOCKED_KEY = 'tmgr.directUploadBlocked';

class StorageUploadStatusError extends Error {
	readonly status: number;

	constructor(status: number) {
		super(`storage responded ${status}`);
		this.name = 'StorageUploadStatusError';
		this.status = status;
	}
}

const isDirectUploadBlocked = (): boolean => {
	try {
		return (
			typeof sessionStorage !== 'undefined' &&
			sessionStorage.getItem(DIRECT_UPLOAD_BLOCKED_KEY) === '1'
		);
	} catch {
		return false;
	}
};

const markDirectUploadBlocked = (): void => {
	try {
		if (typeof sessionStorage !== 'undefined') {
			sessionStorage.setItem(DIRECT_UPLOAD_BLOCKED_KEY, '1');
		}
	} catch {}
};

const shouldFallbackToProxy = (error: unknown): boolean => {
	if (error instanceof StorageUploadStatusError) {
		return error.status < 400 || error.status >= 500;
	}
	if (error instanceof TypeError) {
		return true;
	}
	const name = (error as { name?: string } | null)?.name;
	return name === 'AbortError' || name === 'TimeoutError';
};

/**
 * Uploads straight to object storage. Deliberately `fetch` and not the axios instance: the presigned
 * URL carries its own credentials in the query string, and storage refuses a request that also
 * carries an Authorization header. The signature covers the content type and the exact length, so
 * the type has to be the one the API echoed back and the body has to be the file itself.
 */
export const putToStorage = async (
	target: PresignedUpload,
	file: File,
): Promise<void> => {
	if (hasActiveLocalWorkspace()) {
		await writeLocalFile(target.key, file);
		return;
	}

	const controller = new AbortController();
	const timer = setTimeout(() => controller.abort(), DIRECT_PUT_TIMEOUT_MS);

	try {
		const response = await fetch(target.upload_url, {
			method: 'PUT',
			headers: { 'Content-Type': target.content_type },
			body: file,
			signal: controller.signal,
		});

		if (!response.ok) {
			throw new StorageUploadStatusError(response.status);
		}
	} finally {
		clearTimeout(timer);
	}
};

export const putToStorageWithProgress = (
	target: PresignedUpload,
	file: File,
	onProgress: (percent: number) => void,
): Promise<void> => {
	if (hasActiveLocalWorkspace()) {
		return putToStorage(target, file).then(() => onProgress(100));
	}
	return new Promise((resolve, reject) => {
		const xhr = new XMLHttpRequest();
		xhr.open('PUT', target.upload_url);
		xhr.setRequestHeader('Content-Type', target.content_type);
		xhr.upload.onprogress = (event) => {
			if (event.lengthComputable && event.total > 0) {
				onProgress(Math.round((event.loaded / event.total) * 100));
			}
		};
		xhr.onload = () => {
			if (xhr.status >= 200 && xhr.status < 300) {
				onProgress(100);
				resolve();
			} else {
				reject(new Error(`storage responded ${xhr.status}`));
			}
		};
		xhr.onerror = () => reject(new Error('storage upload failed'));
		xhr.onabort = () => reject(new Error('storage upload aborted'));
		xhr.send(file);
	});
};

export const attachFile = async (
	taskId: number,
	file: File,
	target: PresignedUpload,
): Promise<TaskFile> => {
	const {
		data: { data },
	} = await $axios.post(`/tasks/${taskId}/files`, {
		file_name: file.name,
		file_path: target.key,
		mime_type: target.content_type,
		size_bytes: file.size,
	});

	return data;
};

export const uploadTaskFileViaApi = async (
	taskId: number,
	file: File,
): Promise<TaskFile> => {
	const form = new FormData();
	form.append('file', file, file.name);
	const {
		data: { data },
	} = await $axios.post(`/tasks/${taskId}/files/upload`, form, {
		timeout: 60_000,
	});

	return data;
};

/** presign → PUT → attach, falling back to API-proxied upload when direct storage is unreachable. */
export const uploadTaskFile = async (
	taskId: number,
	file: File,
): Promise<TaskFile> => {
	if (hasActiveLocalWorkspace()) {
		const target = await presignUpload(file);
		await putToStorage(target, file);

		return attachFile(taskId, file, target);
	}

	if (isDirectUploadBlocked()) {
		return uploadTaskFileViaApi(taskId, file);
	}

	const target = await presignUpload(file);
	try {
		await putToStorage(target, file);
	} catch (storageError) {
		if (!shouldFallbackToProxy(storageError)) {
			throw storageError;
		}
		try {
			const uploaded = await uploadTaskFileViaApi(taskId, file);
			markDirectUploadBlocked();
			return uploaded;
		} catch (fallbackError) {
			const status = (
				fallbackError as { response?: { status?: number } } | null
			)?.response?.status;
			if (status === 404 || status === 405) {
				throw storageError;
			}
			throw fallbackError;
		}
	}

	return attachFile(taskId, file, target);
};

export const attachFileToPage = async (
	pageId: number,
	file: File,
	target: PresignedUpload,
	workspaceId?: number,
): Promise<{ id: number }> => {
	const {
		data: { data },
	} = await $axios.post(`/pages/${pageId}/files`, {
		file_name: file.name,
		file_path: target.key,
		mime_type: target.content_type,
		size_bytes: file.size,
		...(workspaceId !== undefined ? { workspace_id: workspaceId } : {}),
	});

	return data;
};

export const uploadPageFile = async (
	pageId: number,
	file: File,
	workspaceId?: number,
): Promise<{ id: number }> => {
	const target = await presignUpload(file, workspaceId);
	await putToStorage(target, file);

	return attachFileToPage(pageId, file, target, workspaceId);
};

export const detachFile = async (fileId: number): Promise<void> => {
	await $axios.delete(`/files/${fileId}`);
};

/**
 * Pulls the bytes through the API and wraps them in an object URL. Still how a download is
 * started - a browser ignores `download` on a cross-origin href - and the fallback for a
 * deployment that does not sign links. The caller owns the returned URL and must revoke it.
 */
export const fetchFileObjectUrl = async (
	fileId: number,
	options: { thumb?: boolean } = {},
): Promise<string> => {
	const { data } = await $axios.get(`/files/${fileId}/content`, {
		responseType: 'blob',
		params: options.thumb ? { thumb: true } : undefined,
	});

	return URL.createObjectURL(data);
};

/** The raw bytes, fetched with the bearer token, for viewers that need to re-wrap or read them. */
export const fetchFileBlob = async (
	fileId: number,
	signal?: AbortSignal,
): Promise<Blob> => {
	const { data } = await $axios.get(`/files/${fileId}/content`, {
		responseType: 'blob',
		signal,
	});

	return data;
};

const signedLinks = createSignedLinkCache({
	context: () => requestCache.getContext(),
	sign: async (fileId: number) => {
		try {
			const {
				data: { data },
			} = await $axios.get(`/files/${fileId}/signed-url`);

			return {
				url: absoluteLinkUrl(data.url, $axios.defaults.baseURL ?? ''),
				expiresAt: Date.parse(data.expires_at),
			};
		} catch (error) {
			// 503 means this deployment has no signing secret; anything else is the caller's problem.
			if (
				(error as { response?: { status?: number } })?.response?.status === 503
			) {
				return null;
			}

			throw error;
		}
	},
});

/**
 * A URL an `<img>` can load: a signed link where the deployment signs them, an object URL
 * otherwise. Pair every call with `releaseFileDisplayUrl` - only the fallback needs revoking.
 *
 * `thumb` asks for the small rendering, which is what a list wants: without it a page of tiles
 * downloads every image at full size to draw them at 48 pixels.
 */
export const fileDisplayUrl = async (
	fileId: number,
	options: { thumb?: boolean } = {},
): Promise<string> => {
	const signed = await signedLinks.get(fileId);
	if (signed) {
		return options.thumb ? withThumbParam(signed) : signed;
	}

	return fetchFileObjectUrl(fileId, options);
};

export const releaseFileDisplayUrl = (url: string | null | undefined): void => {
	if (url?.startsWith('blob:')) {
		URL.revokeObjectURL(url);
	}
};

export interface WorkspaceFile {
	id: number;
	name: string;
	mime_type: string | null;
	size: number | null;
	user_id: number | null;
	created_at: string;
	task: { id: number; key: string | null; title: string | null };
}

export interface WorkspaceFilePage {
	data: WorkspaceFile[];
	meta: {
		current_page: number;
		per_page: number;
		total: number;
		last_page: number;
	};
}

/** One page of everything attached anywhere in the workspace, each row naming its task. */
export const getWorkspaceFiles = async (
	workspaceId: number,
	options: { page?: number; perPage?: number; images?: boolean } = {},
): Promise<WorkspaceFilePage> => {
	const { data } = await $axios.get(`/workspaces/${workspaceId}/files`, {
		params: {
			page: options.page ?? 1,
			per_page: options.perPage ?? 40,
			images: options.images ?? false,
		},
	});

	return data;
};

export const invalidateFileDisplayUrl = (id: number) =>
	signedLinks.invalidate(id);
