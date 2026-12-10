import { createFileRoute } from "@tanstack/react-router";

import { TasksPage } from "../components/tasks/TasksPage";
import { tasksSearchFromUrl } from "../components/tasks/tasksSearch";

export const Route = createFileRoute("/_chat/tasks")({
  validateSearch: tasksSearchFromUrl,
  component: TasksPage,
});
