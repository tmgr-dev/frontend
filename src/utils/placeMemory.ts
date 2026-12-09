export const readPlace = <T>(
	key: string,
	parse: (value: unknown) => T | null,
	storage: Pick<Storage, 'getItem'> | null = safeStorage(),
): T | null => {
	try {
		const raw = storage?.getItem(key);
		return raw ? parse(JSON.parse(raw)) : null;
	} catch {
		return null;
	}
};

export const writePlace = (
	key: string,
	value: unknown,
	storage: Pick<Storage, 'setItem' | 'removeItem'> | null = safeStorage(),
): void => {
	try {
		if (value === null || value === undefined) storage?.removeItem(key);
		else storage?.setItem(key, JSON.stringify(value));
	} catch {
		return;
	}
};

function safeStorage(): Storage | null {
	try {
		return window.localStorage;
	} catch {
		return null;
	}
}
