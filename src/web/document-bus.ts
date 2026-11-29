// Deliberate project-document open request: different from the code/existing
// FileViewer event, so source links never unexpectedly replace the chat split.
import { useEffect, useRef } from "react";

export const DOCUMENT_EVENT = "awui:open-document";

export function openDocument(path: string | null = null): void {
  window.dispatchEvent(new CustomEvent<string | null>(DOCUMENT_EVENT, { detail: path }));
}

export function useDocumentRequests(handler: (path: string | null) => void): void {
  const ref = useRef(handler);
  ref.current = handler;
  useEffect(() => {
    const onOpen = (event: Event) => ref.current((event as CustomEvent<string | null>).detail);
    window.addEventListener(DOCUMENT_EVENT, onOpen);
    return () => window.removeEventListener(DOCUMENT_EVENT, onOpen);
  }, []);
}
