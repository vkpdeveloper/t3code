/** Which Plane board the Tasks page shows, and the task open beside it. */
export interface TasksSearch {
  readonly env?: string;
  /** A Plane account id; absent is the first account. */
  readonly account?: string;
  /** A Plane project identifier, such as `ENG`. */
  readonly project?: string;
  /** A work item identifier, such as `ENG-12`. */
  readonly task?: string;
  /** `1` shows only the tasks assigned to the signed-in Plane account. */
  readonly mine?: string;
}

const text = (value: unknown) =>
  typeof value === "string" && value.trim().length > 0 ? value.trim() : undefined;

export function tasksSearchFromUrl(search: Record<string, unknown>): TasksSearch {
  const env = text(search["env"]);
  const account = text(search["account"]);
  const project = text(search["project"]);
  const task = text(search["task"]);
  const mine = text(search["mine"]) === "1" ? "1" : undefined;
  return {
    ...(env === undefined ? {} : { env }),
    ...(account === undefined ? {} : { account }),
    ...(project === undefined ? {} : { project }),
    ...(task === undefined ? {} : { task }),
    ...(mine === undefined ? {} : { mine }),
  };
}
