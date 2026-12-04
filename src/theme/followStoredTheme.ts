import { applyThemeToDocument } from '@/theme/applyTheme';

const readStored = (key: string): string | null => {
	try {
		return localStorage.getItem(key);
	} catch {
		return null;
	}
};

export const followStoredTheme = (target: Window = window): (() => void) => {
	const apply = () =>
		applyThemeToDocument(
			readStored('theme') || 'default',
			readStored('colorScheme'),
			target.document,
		);
	const onStorage = (event: StorageEvent) => {
		if (
			event.key === null ||
			event.key === 'theme' ||
			event.key === 'colorScheme'
		)
			apply();
	};
	const scheme = target.matchMedia?.('(prefers-color-scheme: dark)');
	apply();
	target.addEventListener('storage', onStorage);
	scheme?.addEventListener?.('change', apply);
	return () => {
		target.removeEventListener('storage', onStorage);
		scheme?.removeEventListener?.('change', apply);
	};
};
