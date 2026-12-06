const LOOPBACK = /^(localhost|127(\.\d{1,3}){3}|\[::1\]|::1)$/i;

const DEFAULT_PORTS: Record<string, string> = {
	'http:': '80',
	'https:': '443',
};

export const isLoopback = (baseUrl: string): boolean => {
	try {
		return LOOPBACK.test(new URL(baseUrl).hostname);
	} catch {
		return false;
	}
};

export const remoteBlocked = (url: string, allowRemote: boolean): boolean => {
	const trimmed = url.trim();
	if (!trimmed || allowRemote) return false;
	try {
		return !LOOPBACK.test(new URL(trimmed).hostname);
	} catch {
		return false;
	}
};

export const endpointOrigin = (baseUrl: string): string | null => {
	try {
		const url = new URL(baseUrl.trim());
		const port = DEFAULT_PORTS[url.protocol];
		if (!port || !url.hostname) return null;
		return `${url.protocol}//${url.hostname.toLowerCase()}:${url.port || port}`;
	} catch {
		return null;
	}
};

export const hostOf = (baseUrl: string): string => {
	try {
		return new URL(baseUrl.trim()).host;
	} catch {
		return baseUrl.trim();
	}
};
