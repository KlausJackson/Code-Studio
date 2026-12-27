// Written by Code Studio. Tells pi about the model that runs on this computer, for one session only.
export default function (pi) {
  const id = process.env.CODE_STUDIO_MODEL, url = process.env.CODE_STUDIO_MODEL_URL;
  if (!id || !url) return;
  const free = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 };
  const contextWindow = Number(process.env.CODE_STUDIO_MODEL_CONTEXT) || 32768;
  pi.registerProvider("local", {
    name: "Model on this computer", baseUrl: url + "/v1", apiKey: "local", api: "openai-completions",
    models: [{ type: "chat", id, name: id, reasoning: false, input: ["text"], cost: free, contextWindow, maxTokens: Math.min(8192, contextWindow / 4) }],
  });
}
