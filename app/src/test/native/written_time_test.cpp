#include <cassert>
#include <vector>
#include "../../main/jni/window-dataspace/written_time.h"

using namespace nwt;

struct Surface {
    int64_t acquired;
};

struct Stats {
    std::vector<Surface*> surfaces;
};

static int released;

static int64_t written(std::vector<Surface*> surfaces) {
    Stats stats {surfaces};
    released = 0;
    return writtenTime<Stats, Surface>(
            &stats,
            [](Stats* s, Surface*** out, size_t* count) {
                *out = s->surfaces.empty() ? nullptr : s->surfaces.data();
                *count = s->surfaces.size();
            },
            [](Stats*, Surface* surface) {
                assert(surface != nullptr);
                return surface->acquired;
            },
            [](Surface** list) {
                assert(list != nullptr);
                released++;
            });
}

static void thePicturesSurfaceHasTheTime() {
    Surface background {kWithoutFence}, video {5'000'000}, older {4'000'000};
    assert(written({&background, &video}) == 5'000'000);
    assert(released == 1);
    assert(written({&video, &background, &older}) == 5'000'000);
    // A surface that is gone by now must not be asked about.
    assert(written({nullptr, &video}) == 5'000'000);
}

static void noFenceNoPictureAndAnOpenFenceAreToldApart() {
    Surface without {kWithoutFence}, open {kPending};
    assert(written({&without}) == kWithoutFence);
    assert(written({&open}) == kUnknown);
    assert(written({nullptr}) == kUnknown);
    assert(released == 1);
    assert(written({}) == kUnknown);
    assert(released == 0);
}

static void answersComeInOrderAndTheOldestGoFirst() {
    Answers answers;
    Answer answer {};
    assert(!answers.take(&answer));
    for (int64_t id = 1; id <= 6; id++) answers.add({id, id * 10, id * 100});
    for (int64_t id = 3; id <= 6; id++) {
        assert(answers.take(&answer));
        assert(answer.id == id && answer.written == id * 10 && answer.taken == id * 100);
    }
    assert(!answers.take(&answer));
}

int main() {
    thePicturesSurfaceHasTheTime();
    noFenceNoPictureAndAnOpenFenceAreToldApart();
    answersComeInOrderAndTheOldestGoFirst();
}
