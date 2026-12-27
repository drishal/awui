// A path as a row shows it: workspace-relative when the file is inside the
// project, as given when it is not. Pure and shared (src/shared) so the server
// and every client shorten a path the same way; the web's turns.ts re-exports
// it for the components that have always imported it from there.

/** A Windows folder, by its drive: its paths come with either slash and any case, on whichever computer they are shown. */
const WINDOWS_FOLDER = /^[a-z]:[\\/]/i;

/** Show workspace-relative paths when the file is inside the project. */
export function relativePath(path: string, workspace: string): string {
  if (WINDOWS_FOLDER.test(workspace)) {
    const forward = path.replaceAll("\\", "/");
    const base = `${workspace.replaceAll("\\", "/").replace(/\/$/, "")}/`;
    return forward.slice(0, base.length).toLowerCase() === base.toLowerCase() ? forward.slice(base.length) : path;
  }
  const base = workspace.endsWith("/") ? workspace : `${workspace}/`;
  return path.startsWith(base) ? path.slice(base.length) : path;
}
