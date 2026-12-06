// The C++ polyglot module (`polyglot_cpp`): the conformance module's `conf.integrate`, written
// against the WIT world `concordia:game/gameplay` through wit-bindgen's C++ bindings. It must
// behave bit for bit like the Rust module (`crates/concordia-script-wasm/tests/polyglot.rs`).
#include <cstring>
#include <initializer_list>
#include <string_view>
#include <vector>

#include "gameplay_cpp.h"

namespace types = concordia::game::types;

namespace {

// Type descriptions: canonical JSON of `concordia_reflect::TypeDesc`, as the Rust module declares them.
constexpr std::string_view kPosition =
    R"({"name":"conf.Position","docs":"A 2D position.","shape":{"Struct":{"fields":[)"
    R"({"name":"x","ty":{"Named":"f32"},"docs":"X.","optional":false},)"
    R"({"name":"y","ty":{"Named":"f32"},"docs":"Y.","optional":false}],"deny_unknown":false}},)"
    R"("default":{"x":0.0,"y":0.0}})";
constexpr std::string_view kVelocity =
    R"({"name":"conf.Velocity","docs":"A 2D velocity (units per simulated second).",)"
    R"("shape":{"Struct":{"fields":[{"name":"x","ty":{"Named":"f32"},"docs":"X.","optional":false},)"
    R"({"name":"y","ty":{"Named":"f32"},"docs":"Y (not in the `layout2` build).","optional":false}],)"
    R"("deny_unknown":false}},"default":{"x":0.0,"y":0.0}})";

// A row of `conf.Position` or `conf.Velocity`: two little-endian f32, no padding.
struct Vec2 {
  float x;
  float y;
};
static_assert(sizeof(Vec2) == 8);
constexpr size_t kIdBytes = 16;

wit::vector<wit::string> strings(std::initializer_list<std::string_view> items) {
  auto out = wit::vector<wit::string>::allocate(items.size());
  size_t i = 0;
  for (auto item : items) out.initialize(i++, wit::string::from_view(item));
  return out;
}

types::Column const* find(types::Batch const& batch, std::string_view name) {
  for (size_t i = 0; i < batch.columns.size(); ++i)
    if (batch.columns[i].name.get_view() == name) return &batch.columns[i];
  return nullptr;
}

// Decodes a column of `rows` Vec2 rows; false if it's missing or the wrong size.
bool read(types::Batch const& batch, std::string_view name, size_t rows, std::vector<Vec2>& out) {
  auto column = find(batch, name);
  if (column == nullptr || column->data.size() != rows * sizeof(Vec2)) return false;
  out.resize(rows);
  std::memcpy(out.data(), column->data.data(), column->data.size());
  return true;
}

std::expected<types::RunOutput, wit::string> fail(std::string_view message) {
  return std::unexpected(wit::string::from_view(message));
}

std::expected<types::RunOutput, wit::string> integrate(types::TickContext const& ctx,
                                                       types::Batch const& batch) {
  if (batch.ids.size() % kIdBytes != 0) return fail("batch ids are not 16-byte rows");
  size_t const rows = batch.ids.size() / kIdBytes;
  std::vector<Vec2> velocities, positions;
  if (!read(batch, "conf.Velocity", rows, velocities)) return fail("conf.Velocity column is missing or malformed");
  if (!read(batch, "conf.Position", rows, positions)) return fail("conf.Position column is missing or malformed");
  for (size_t i = 0; i < rows; ++i) {
    positions[i].x += velocities[i].x * ctx.dt;
    positions[i].y += velocities[i].y * ctx.dt;
  }
  auto data = wit::vector<uint8_t>::allocate(rows * sizeof(Vec2));
  if (rows > 0) std::memcpy(data.data(), positions.data(), rows * sizeof(Vec2));
  auto writes = wit::vector<types::Column>::allocate(1);
  writes.initialize(0, types::Column{wit::string::from_view("conf.Position"), std::move(data)});
  return types::RunOutput{std::move(writes), wit::vector<types::Command>()};
}

}  // namespace

types::ModuleDesc exports::gameplay::Describe() {
  auto processors = wit::vector<types::ProcessorDesc>::allocate(1);
  processors.initialize(0, types::ProcessorDesc{
                               wit::string::from_view("conf.integrate"),
                               types::Phase::kPostPhysics,
                               strings({"conf.Velocity"}),
                               strings({"conf.Position"}),
                               strings({}), strings({}), strings({}), strings({}), strings({}),
                           });
  return types::ModuleDesc{
      wit::string::from_view("polyglot_cpp"),
      1,
      strings({}),
      strings({kPosition, kVelocity}),
      strings({}),
      wit::vector<types::TraitDesc>(),
      std::move(processors),
  };
}

std::expected<types::RunOutput, wit::string> exports::gameplay::Run(wit::string processor,
                                                                      types::TickContext ctx,
                                                                      types::Batch batch) {
  if (processor.get_view() == "conf.integrate") return integrate(ctx, batch);
  return fail("unknown processor");
}
