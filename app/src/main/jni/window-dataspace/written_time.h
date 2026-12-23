#pragma once

// When a picture was written, from the answer to a transaction that went along with it
// (ASurfaceTransactionStats): the acquire time is when the picture's fence opened. Kept free of
// Android headers so the host tests can run it.

#include <pthread.h>

#include <cstddef>
#include <cstdint>

namespace nwt {

constexpr int64_t kUnknown = 0;            // no picture went along, or its fence has not opened yet
constexpr int64_t kWithoutFence = -1;      // written before it was handed over
constexpr int64_t kPending = INT64_MAX;    // Fence::SIGNAL_TIME_PENDING

struct Answer {
    int64_t id;
    int64_t written;
    int64_t taken;
};

// The transaction's surfaces are the picture's and whatever else changed with it; only a surface
// with a new picture has a time. A surface that is gone by now is null, and asking about it aborts.
template <typename Stats, typename Surface, typename GetSurfaces, typename GetAcquireTime, typename ReleaseSurfaces>
int64_t writtenTime(Stats* stats, GetSurfaces getSurfaces, GetAcquireTime getAcquireTime,
                    ReleaseSurfaces releaseSurfaces) {
    Surface** surfaces = nullptr;
    size_t count = 0;
    getSurfaces(stats, &surfaces, &count);
    int64_t written = kUnknown;
    for (size_t i = 0; i < count && surfaces != nullptr; i++) {
        if (surfaces[i] == nullptr) continue;
        const int64_t time = getAcquireTime(stats, surfaces[i]);
        if (time == kPending) continue;
        if (time > 0) {
            if (time > written) written = time;
        } else if (written == kUnknown) {
            written = kWithoutFence;
        }
    }
    if (surfaces != nullptr) releaseSurfaces(surfaces);
    return written;
}

// The answers come on a binder thread and wait here for the app to ask. A plain mutex: std::mutex
// would link the C++ runtime's error reporting.
class Answers {
public:
    void add(const Answer& answer) {
        pthread_mutex_lock(&lock_);
        if (count_ == kKept) {
            first_ = (first_ + 1) % kKept;
            count_--;
        }
        kept_[(first_ + count_++) % kKept] = answer;
        pthread_mutex_unlock(&lock_);
    }

    bool take(Answer* answer) {
        pthread_mutex_lock(&lock_);
        const bool any = count_ > 0;
        if (any) {
            *answer = kept_[first_];
            first_ = (first_ + 1) % kKept;
            count_--;
        }
        pthread_mutex_unlock(&lock_);
        return any;
    }

private:
    static constexpr size_t kKept = 4;
    pthread_mutex_t lock_ = PTHREAD_MUTEX_INITIALIZER;
    Answer kept_[kKept] {};
    size_t first_ = 0;
    size_t count_ = 0;
};

}  // namespace nwt
