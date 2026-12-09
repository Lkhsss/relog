<script setup lang="ts">
import axios from 'axios'
import { ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

const route = useRoute()
const router = useRouter()
const username = ref('')
const password = ref('')
const error = ref('')
const loading = ref(false)

async function submit() {
  loading.value = true
  error.value = ''
  try {
    await axios.post('/api/login', {
      username: username.value,
      password: password.value,
    })
    const redirect = route.query.redirect
    await router.replace(typeof redirect === 'string' ? redirect : '/')
  } catch (reason) {
    error.value =
      axios.isAxiosError(reason) && reason.response?.status === 401
        ? 'Incorrect username or password'
        : 'Login failed. Check the server connection and try again'
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <main class="flex min-h-screen items-center justify-center bg-bg px-4">
    <form
      class="w-full max-w-sm rounded-2xl border border-white/60 bg-white/70 p-8 shadow-lg shadow-black/5 backdrop-blur"
      @submit.prevent="submit"
    >
      <div class="mb-6 text-center">
        <img src="/logo.webp" alt="ReLog" class="mx-auto mb-3 size-12 rounded-full" />
        <h1 class="text-xl font-semibold text-text-hover">Sign in to ReLog</h1>
      </div>

      <label class="mb-1 block text-sm text-text-hover select-none" for="username">Username</label>
      <input
        id="username"
        v-model="username"
        autocomplete="username"
        required
        class="mb-4 w-full rounded-lg border border-black/10 bg-white px-3 py-2 text-sm outline-none focus:border-primary-200"
      />

      <label class="mb-1 block text-sm text-text-hover select-none" for="password">Password</label>
      <input
        id="password"
        v-model="password"
        type="password"
        autocomplete="current-password"
        required
        class="mb-4 w-full rounded-lg border border-black/10 bg-white px-3 py-2 text-sm outline-none focus:border-primary-200"
      />

      <p v-if="error" role="alert" class="mb-3 text-sm text-rose-600">{{ error }}</p>
      <button
        type="submit"
        :disabled="loading"
        class="w-full rounded-lg bg-primary-200 px-3 py-2 text-sm font-medium text-white transition-opacity hover:opacity-90 disabled:opacity-50 select-none"
      >
        {{ loading ? 'Signing in…' : 'Sign in' }}
      </button>
    </form>
  </main>
</template>
