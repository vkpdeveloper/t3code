import { describe, expect, it } from "@effect/vitest";
import * as Schema from "effect/Schema";

import { MachineAgentMessage } from "./machineAgent.ts";

const decode = Schema.decodeUnknownSync(Schema.fromJsonString(MachineAgentMessage));

// Lines as t3-machine-agent prints them (macOS, then Linux fields it fills in there).
const AGENT_LINES = [
  '{"agentVersion":"0.1.0","arch":"aarch64","capabilities":{"battery":false,"containers":false,"cpuPressure":false,"fans":false,"ioPressure":false,"memoryPressure":true,"pendingUpdates":true,"services":false,"temperature":false,"thermalThrottle":true},"hostname":"macmini","kernel":"27.0.0","os":"macos","osName":"macOS 27.0.1","protocolVersion":1,"type":"hello","v":1}',
  '{"battery":null,"cpu":{"count":8,"loadAverage":[4.46,4.66,5.93],"pressureSome60":null,"utilization":0.348,"utilization1m":0.348},"cpuTemperatureCelsius":null,"disks":[{"freeBytes":200196366189,"mount":"/","totalBytes":494384795648}],"fansRpm":null,"ioPressureFull60":null,"memory":{"availableBytes":11493015552,"darwinPressureLevel":1,"pressureFull10":null,"pressureSome10":null,"swapTotalBytes":3221225472,"swapUsedBytes":2269904896,"totalBytes":17179869184,"zramUsedBytes":null},"sampledAt":1796857414316,"thermalThrottled":null,"topByCpu":[{"count":1,"cpuCores":0.78,"memoryBytes":746504192,"name":"T3 Code (Beta) Helper (Renderer)","processes":[{"pid":39712,"startTimeMs":1796786701000}]}],"topByMemory":[],"type":"snapshot","uptimeSeconds":1200,"v":1}',
  '{"battery":{"charging":false,"chargeLimitPercent":80,"healthPercent":63,"onPower":true,"percent":100},"cpu":{"count":16,"loadAverage":[0.5,0.4,0.3],"pressureSome60":1.2,"utilization":0.05,"utilization1m":0.04},"cpuTemperatureCelsius":74,"disks":[{"freeBytes":1,"label":"data","mount":"/home","totalBytes":2}],"fansRpm":[2100],"ioPressureFull60":0,"memory":{"availableBytes":1,"darwinPressureLevel":null,"pressureFull10":0,"pressureSome10":0.5,"swapTotalBytes":0,"swapUsedBytes":0,"totalBytes":2,"zramUsedBytes":4096},"sampledAt":1,"thermalThrottled":false,"topByCpu":[],"topByMemory":[],"type":"snapshot","uptimeSeconds":0,"v":1}',
  '{"caches":null,"containers":null,"devServers":null,"pendingUpdates":null,"services":null,"type":"slow","v":1,"worktrees":null,"worktreesScannedAt":null}',
  '{"caches":[{"bytes":10,"kind":"cargo-target","path":"/w/a/target"}],"containers":[{"name":"db","state":"running"}],"devServers":[{"name":"web","url":"https://web.localhost"}],"pendingUpdates":3,"services":{"failedUnits":["backup.service"],"watched":[{"scope":"user","state":"active","unit":"syncthing.service"}]},"type":"slow","v":1,"worktrees":[{"modifiedAt":5,"path":"/w/a","totalBytes":20,"uniqueBytes":12}],"worktreesScannedAt":5}',
  '{"points":[{"cpuUtilization":0.348,"memoryUsedBytes":5686853632,"sampledAt":1796857410000}],"requestId":"h1","type":"history","v":1}',
  '{"requestId":"r1","type":"done","v":1}',
  '{"message":"Could not end that process.","requestId":"k1","type":"error","v":1}',
  '{"message":"unknown command","requestId":null,"type":"error","v":1}',
];

describe("machine agent protocol", () => {
  it("decodes every message type the agent prints", () => {
    const types = AGENT_LINES.map((line) => decode(line).type);
    expect(new Set(types)).toEqual(
      new Set(["hello", "snapshot", "slow", "history", "done", "error"]),
    );
  });

  it("rejects another protocol version", () => {
    expect(() => decode('{"requestId":"r1","type":"done","v":2}')).toThrow();
  });
});
