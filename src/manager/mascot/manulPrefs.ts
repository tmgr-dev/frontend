export const MANUL_VISIBLE_KEY = 'tmgr.manul.visible';
export const MANUL_MUTED_KEY = 'tmgr.manul.muted';
export const MANUL_POS_KEY = 'tmgr.manul.pos';

export interface ManulSavedPos {
	x: number;
	y: number;
}

function getStorage(): Storage | null {
	try {
		return typeof window !== 'undefined' ? window.localStorage : null;
	} catch {
		return null;
	}
}

export function loadManulVisible(): boolean {
	try {
		const raw = getStorage()?.getItem(MANUL_VISIBLE_KEY);
		if (raw === '0' || raw === 'false') return false;
		return true;
	} catch {
		return true;
	}
}

export function saveManulVisible(visible: boolean): void {
	try {
		getStorage()?.setItem(MANUL_VISIBLE_KEY, visible ? '1' : '0');
	} catch {
		// ignore storage errors
	}
}

export function loadManulMuted(): boolean {
	try {
		const raw = getStorage()?.getItem(MANUL_MUTED_KEY);
		return raw === '1' || raw === 'true';
	} catch {
		return false;
	}
}

export function saveManulMuted(muted: boolean): void {
	try {
		getStorage()?.setItem(MANUL_MUTED_KEY, muted ? '1' : '0');
	} catch {
		// ignore storage errors
	}
}

export function loadManulPos(): ManulSavedPos | null {
	try {
		const raw = getStorage()?.getItem(MANUL_POS_KEY);
		if (!raw) return null;
		const parsed = JSON.parse(raw) as Partial<ManulSavedPos>;
		if (
			typeof parsed.x === 'number' &&
			Number.isFinite(parsed.x) &&
			typeof parsed.y === 'number' &&
			Number.isFinite(parsed.y)
		) {
			return { x: parsed.x, y: parsed.y };
		}
		return null;
	} catch {
		return null;
	}
}

export function saveManulPos(pos: ManulSavedPos | null): void {
	try {
		const storage = getStorage();
		if (!storage) return;
		if (!pos) {
			storage.removeItem(MANUL_POS_KEY);
		} else {
			storage.setItem(MANUL_POS_KEY, JSON.stringify(pos));
		}
	} catch {
		// ignore storage errors
	}
}
