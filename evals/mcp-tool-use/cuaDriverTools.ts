// oxlint-disable effecttsgo/node-builtin-import, effecttsgo/global-timers -- talks MCP to the real Cua Driver over stdio
/**
 * Computer Use's tools are Cua Driver's own, so the eval reads them from a real Cua Driver as T3
 * starts it for agents. `CUA_DRIVER` points at another build, such as Linux's, when this machine
 * has no /Applications/CuaDriver.app.
 */
import * as NodeChildProcess from "node:child_process";
import * as NodeReadline from "node:readline";

import { mcpServerVariableRecord } from "@t3tools/contracts/agentTools";

import { COMPUTER_USE_MCP_SERVER } from "../../apps/server/src/computer/ComputerUse.ts";

/** How Claude Code names the server's tools: `mcp__cua-driver__click`. */
export const CUA_DRIVER_PREFIX = `mcp__${COMPUTER_USE_MCP_SERVER.name}__`;

interface CuaDriverTool {
  readonly name: string;
  readonly description?: string;
  readonly inputSchema?: unknown;
}

const request = (id: number, method: string, params: unknown = {}) =>
  `${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`;

/** `tools/list`, prefixed and shaped as the Messages API takes tools. */
export const readCuaDriverTools = () =>
  new Promise<ReadonlyArray<{ name: string; description: string; input_schema: unknown }>>(
    (resolve, reject) => {
      const { transport } = COMPUTER_USE_MCP_SERVER;
      if (transport.type !== "stdio") throw new Error("Computer Use's server runs over stdio.");
      const child = NodeChildProcess.spawn(
        process.env.CUA_DRIVER ?? transport.command,
        transport.args,
        {
          stdio: ["pipe", "pipe", "ignore"],
          env: { ...process.env, ...mcpServerVariableRecord(transport.env) },
        },
      );
      const timer = setTimeout(() => {
        child.kill();
        reject(new Error("Cua Driver did not list its tools within 30 seconds."));
      }, 30_000);
      child.once("error", (cause) => {
        clearTimeout(timer);
        reject(new Error(`Could not start Cua Driver. Set CUA_DRIVER to its binary. ${cause}`));
      });
      NodeReadline.createInterface({ input: child.stdout }).on("line", (line) => {
        const message = JSON.parse(line) as { id?: number; result?: { tools?: CuaDriverTool[] } };
        if (message.id === 1) {
          child.stdin.write(
            `${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`,
          );
          child.stdin.write(request(2, "tools/list"));
        } else if (message.id === 2) {
          clearTimeout(timer);
          child.stdin.end();
          child.kill();
          resolve(
            (message.result?.tools ?? []).map((tool) => ({
              name: `${CUA_DRIVER_PREFIX}${tool.name}`,
              description: tool.description ?? "",
              input_schema: tool.inputSchema ?? { type: "object" },
            })),
          );
        }
      });
      child.stdin.write(
        request(1, "initialize", {
          protocolVersion: "2025-06-18",
          capabilities: {},
          clientInfo: { name: "mcp-tool-use-eval", version: "0" },
        }),
      );
    },
  );
