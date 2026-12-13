export type PerfMode = 'enforce' | 'report';

export function perfMode(env: { CI?: string; GLINTSHOT_PERF?: string }): PerfMode {
  if (env.GLINTSHOT_PERF === 'enforce' || env.GLINTSHOT_PERF === 'report') {
    return env.GLINTSHOT_PERF;
  }
  const ci = env.CI ?? '';
  return ci !== '' && ci !== 'false' && ci !== '0' ? 'report' : 'enforce';
}
