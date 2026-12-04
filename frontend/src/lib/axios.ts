import axios from "axios";
import { getApiBaseUrl } from "./config";
import { getAccessKey } from "./auth";
import { chatApiOrigin } from "./chatTransport";

const axiosInstance = axios.create({
  baseURL: getApiBaseUrl(),
  timeout: 30000,
  headers: {
    "Content-Type": "application/json",
  },
});

// Remote access auth: attach access key on every request (empty key on localhost desktop; backend skips auth by IP)
axiosInstance.interceptors.request.use((config) => {
  // The client is initialized once per page. If a different tab changes
  // the backend, reject stale requests before attaching the current key.
  if (typeof window !== "undefined") {
    chatApiOrigin(window.location.href, getApiBaseUrl(), config.baseURL || "");
  }
  const key = getAccessKey();
  if (key) {
    config.headers["X-Access-Key"] = key;
  }
  return config;
});

export default axiosInstance;
