export const CODE = "https://github.com/druxvh/Dex";
/** The address of the signed disk image, once there is one. */
const DOWNLOAD: string | null = null;

/** GitHub's own mark. */
const MARK =
  "M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z";

export const GitHubMark = () => (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d={MARK} />
  </svg>
);

const Forward = () => (
  <svg viewBox="0 0 16 16" className="forward" aria-hidden="true">
    <path d="M3 8h9.500M8.800 4.200 12.600 8l-3.800 3.800" />
  </svg>
);

/** The button that everything on the page leads to. */
export const Get = () => (
  <a className="button button-main" href={DOWNLOAD ?? `${CODE}#run-it`}>
    {DOWNLOAD ? "Download for Mac" : "Get Dex"}
    <Forward />
  </a>
);
