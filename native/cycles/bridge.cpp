// In-process adapter for the standalone Cycles library. No Blender, Python,
// temporary scene files, window or OpenGL context is involved.
#include "device/device.h"
#ifdef WITH_CUDA
#  include "device/cuda/util.h"
#endif
#ifdef WITH_OPTIX
#  include "device/optix/device_impl.h"
#endif
#ifdef WITH_HIP
#  include "device/hip/util.h"
#endif
#include "graph/node_xml.h"
#include "scene/background.h"
#include "scene/bake.h"
#include "scene/camera.h"
#include "scene/integrator.h"
#include "scene/light.h"
#include "scene/mesh.h"
#include "scene/object.h"
#include "scene/scene.h"
#include "scene/shader.h"
#include "scene/shader_graph.h"
#include "scene/shader_nodes.h"
#include "session/buffers.h"
#include "session/output_driver.h"
#include "session/session.h"
#include "util/log.h"
#include "util/path.h"
#include "util/transform.h"

#include <algorithm>
#include <cstdio>
#include <mutex>
#include <stdexcept>
#include <string_view>

namespace {
using namespace ccl;

// Cycles C++ SDK bindings. All borrowed data is assembled and owned by Rust.
// Session::wait and destruction join the rendering threads before returning.
template<class T> struct Slice {
  const T *data;
  size_t len;
  const T *begin() const { return data; }
  const T *end() const { return data + len; }
  const T &operator[](size_t i) const { return data[i]; }
};
struct Vertex {
  float position[3], normal[3], generated[3], uv[2];
  unsigned char color[4];
};
struct Triangle { int index[3], material, smooth; };
struct Shape {
  Slice<unsigned> vertices;
  Slice<Triangle> triangles;
  Slice<unsigned> materials;
};
struct Part {
  float matrix[12], color[3];
  unsigned int random_id;
};
struct Property { const char *key, *value; };
struct HitField { const char *socket, *name; unsigned int alpha; };
struct ShaderSpec {
  const char *kind;
  Slice<Property> props;
  Slice<int> tiles;
  Slice<HitField> hits;
};
struct LinkSpec { size_t from, to; const char *output, *input; };
struct GraphSpec { Slice<ShaderSpec> nodes; Slice<LinkSpec> links; };
static_assert(sizeof(Vertex) == 48 && sizeof(Triangle) == 20 && sizeof(Part) == 64);

enum class Backend : unsigned int { CPU, CUDA, HIP, HIP_RT, OPTIX };
struct Capabilities {
  int ordinal;
  unsigned int driver, ray_tracing;
  int compute;
  char name[128], arch[32];
};

struct Bake {
  int part;
  const float *primitive;
  const float *differential;
};

struct Request {
  int width, height, samples, bounces;
  Backend backend;
  int ortho;
  float camera[12], view_height, sun[3], energy;
  int ordinal, parts;
  Slice<const char *> fields;
  const float *channels;
  const Part *part;
  const Vertex *vertex;
  const Shape *shapes;
  Slice<GraphSpec> shaders;
  const char *root;
  const Bake *bake;
  void *user;
  int (*update)(void *, const float *, int);
};

float3 xyz(const float *v) { return make_float3(v[0], v[1], v[2]); }
Transform matrix(const float *m) {
  return make_transform(m[0],m[1],m[2],m[3],m[4],m[5],m[6],m[7],m[8],m[9],m[10],m[11]);
}

class Pixels final : public OutputDriver {
  const Request &r;
  Progress &progress;
  vector<float> rgba;
 public:
  Pixels(const Request &r, Progress &progress)
      : r(r), progress(progress), rgba(size_t(r.width)*r.height*4) {}
  bool read_render_tile(const Tile &tile) override {
    if (!r.bake) return false;
    if (tile.size.x != r.width || tile.size.y != r.height ||
        !tile.set_pass_pixels("BakePrimitive", 3, r.bake->primitive) ||
        !tile.set_pass_pixels("BakeDifferential", 4, r.bake->differential)) {
      progress.set_error("Cycles could not read the UV bake passes");
      return false;
    }
    return true;
  }
  bool update_render_tile(const Tile &tile) override {
    if (tile.size.x != r.width || tile.size.y != r.height || progress.get_cancel())
      return false;
    if (!tile.get_pass_pixels("combined", 4, rgba.data()))
      return false;
    r.update(r.user, rgba.data(), progress.get_current_sample());
    return true;
  }
  void write_render_tile(const Tile &tile) override { update_render_tile(tile); }
};

void shader_graph(Scene *scene, Shader *shader, const GraphSpec &spec) {
  auto graph = make_unique<ShaderGraph>();
  XMLReader reader;
  vector<ShaderNode *> nodes{graph->output()};
  for (const auto &n : spec.nodes) {
    const NodeType *type = NodeType::find(ustring(n.kind));
    if (!type || type->type != NodeType::SHADER || !type->create)
      throw std::runtime_error(std::string("Unknown Cycles node: ") + n.kind);
    auto *node = graph->create_node(type);
    // Let Cycles' own socket reader set typed values. There is no serialized
    // scene or markup parsing. Every property is a literal string.
    xml_document doc;
    auto item = doc.append_child(n.kind);
    for (const auto &prop : n.props)
      item.append_attribute(prop.key).set_value(prop.value);
    for (const SocketType &socket : type->inputs) {
      if (socket.type != SocketType::ENUM) continue;
      const auto attr = item.attribute(socket.name.c_str());
      if (attr && !socket.enum_values->exists(ustring(attr.value())))
        throw std::runtime_error(std::string("Invalid Cycles setting ") + n.kind + "." +
                                 socket.name.c_str() + " = " + attr.value());
    }
    xml_read_node(reader, node, item);
    if (n.hits.len && std::string_view(n.kind) == "raycast") {
      for (const auto &hit : n.hits)
        static_cast<RaycastNode *>(node)->add_output_attribute_socket(ustring(hit.name),
            hit.alpha ? RaycastNode::ATTR_OUTPUT_FLOAT_ALPHA : RaycastNode::ATTR_OUTPUT_FLOAT3,
            ustring(hit.socket));
    }
    if (n.tiles.len && std::string_view(n.kind) == "image_texture") {
      array<int> tiles;
      for (int tile : n.tiles) tiles.push_back_slow(tile);
      static_cast<ImageTextureNode *>(node)->set_tiles(tiles);
    }
    nodes.push_back(node);
  }
  for (const auto &link : spec.links) {
    ShaderOutput *out = nullptr;
    ShaderInput *in = nullptr;
    for (auto *s : nodes.at(link.from)->outputs)
      if (s->socket_type.name == link.output) out = s;
    for (auto *s : nodes.at(link.to)->inputs)
      if (s->socket_type.name == link.input) in = s;
    if (!in || !out)
      throw std::runtime_error(std::string("Unknown Cycles socket: ") + link.output + " to " + link.input);
    graph->connect(out, in);
    if (!in->link) throw std::runtime_error("Incompatible Cycles socket types");
  }
  shader->set_graph(std::move(graph));
  shader->tag_update(scene);
}

void setup(Scene *scene, const Request &r) {
  Camera *camera = scene->camera;
  camera->set_matrix(matrix(r.camera));
  camera->set_full_width(r.width);
  camera->set_full_height(r.height);
  camera->set_camera_type(r.ortho ? CAMERA_ORTHOGRAPHIC : CAMERA_PERSPECTIVE);
  if (!r.ortho) camera->set_fov(r.view_height);
  camera->set_nearclip(0.00001f);
  camera->set_farclip(1.e10f);
  const float half_height = r.ortho ? 0.5f*r.view_height : 1.f;
  camera->viewplane = BoundBox2D(make_float2(half_height*r.width/r.height, half_height));
  camera->need_flags_update = true;
  scene->integrator->set_max_bounce(r.bounces);
  scene->integrator->set_use_denoise(false);

  shader_graph(scene, scene->default_background, r.shaders[0]);
  scene->background->set_transparent(true);
  if (r.energy > 0) {
    shader_graph(scene, scene->default_light, r.shaders[1]);
    auto *light = scene->create_node<SunLight>();
    light->set_normalize(true);
    light->set_strength(make_float3(r.energy));
    light->set_angle(0.10f);
    array<Node *> shaders;
    shaders.push_back_slow(scene->default_light);
    light->set_used_shaders(shaders);
    auto *obj = scene->create_node<Object>();
    obj->set_geometry(light);
    obj->set_tfm(transform_inverse(make_transform_frame(xyz(r.sun))));
    obj->set_visibility(PATH_RAY_VISIBILITY_ALL & ~PATH_RAY_VISIBILITY_CAMERA);
  }

  vector<Shader *> materials;
  for (size_t i = 2; i < r.shaders.len; ++i) {
    auto *shader = scene->create_node<Shader>();
    shader_graph(scene, shader, r.shaders[i]);
    shader->set_pass_id(int(materials.size()) + 1);
    materials.push_back(shader);
  }
  for (int p = 0; p < r.parts; ++p) {
    const Shape &shape = r.shapes[p];
    if (!shape.triangles.len) continue;
    const Part &part = r.part[p];
    Mesh *mesh = scene->create_node<Mesh>();
    array<Node *> shaders;
    for (auto slot : shape.materials) shaders.push_back_slow(materials.at(slot));
    mesh->set_used_shaders(shaders);
    mesh->resize_mesh(int(shape.vertices.len), int(shape.triangles.len));
    auto *positions = mesh->get_position_for_write();
    auto *normals = mesh->attributes.add(ATTR_STD_VERTEX_NORMAL)->data_for_write<packed_normal>();
    auto *generated = mesh->attributes.add(ATTR_STD_GENERATED)->data_for_write<packed_float3>();
    for (size_t i = 0; i < shape.vertices.len; ++i) {
      const auto &v = r.vertex[shape.vertices[i]];
      positions[i] = xyz(v.position);
      normals[i] = packed_normal(xyz(v.normal));
      generated[i] = xyz(v.generated);
    }
    auto *uv = mesh->attributes.add(ATTR_STD_UV)->data_for_write<float2>();
    auto *colors = mesh->attributes.add(ATTR_STD_VERTEX_COLOR)->data_for_write<uchar4>();
    vector<float4 *> channels;
    for (auto name : r.fields) {
      auto *attr = mesh->attributes.add(ustring(name), TypeRGBA, ATTR_ELEMENT_CORNER);
      channels.push_back(attr->data_for_write<float4>());
    }
    int i = 0;
    for (const Triangle &tri : shape.triangles) {
      for (int j = 0; j < 3; ++j) {
        const auto src = shape.vertices[tri.index[j]];
        const Vertex &v = r.vertex[src];
        mesh->get_triangles()[3*i+j] = tri.index[j];
        uv[3*i+j] = make_float2(v.uv[0], v.uv[1]);
        colors[3*i+j] = make_uchar4(v.color[0],v.color[1],v.color[2],v.color[3]);
        for (size_t f = 0; f < r.fields.len; ++f) {
          const float *sample = r.channels + 4*(src*r.fields.len+f);
          channels[f][3*i+j] = make_float4(sample[0],sample[1],sample[2],sample[3]);
        }
      }
      mesh->get_shader()[i] = tri.material;
      mesh->get_smooth()[i] = tri.smooth != 0;
      ++i;
    }
    mesh->tag_triangles_modified();
    mesh->tag_shader_modified();
    mesh->tag_smooth_modified();
    auto *object = scene->create_node<Object>();
    object->set_geometry(mesh);
    object->set_tfm(matrix(part.matrix));
    object->set_color(xyz(part.color));
    object->set_random_id(part.random_id);
    object->set_pass_id(p + 1);
    if (r.bake && r.bake->part == p) object->set_is_bake_target(true);
  }

  if (r.bake) {
    scene->bake_manager->set_baking(scene, true);
  }

  auto *pass = scene->create_node<Pass>();
  pass->set_name(ustring("combined"));
  pass->set_type(PASS_COMBINED);
}

DeviceType device_type(Backend backend) {
  switch (backend) {
    case Backend::CPU: return DEVICE_CPU;
    case Backend::CUDA: return DEVICE_CUDA;
#ifdef WITH_OPTIX
    case Backend::OPTIX: return DEVICE_OPTIX;
#endif
#ifdef WITH_HIPRT
    case Backend::HIP_RT: return DEVICE_HIP;
#endif
#ifdef WITH_HIP
    case Backend::HIP: return DEVICE_HIP;
#endif
    default: return DEVICE_NONE;
  }
}

DeviceInfo selected(const Request &r) {
  const auto type = device_type(r.backend);
  for (auto info : Device::available_devices(DEVICE_MASK(type))) {
    if (info.type != type || info.num != r.ordinal) continue;
    if (type == DEVICE_HIP) info.use_hardware_raytracing = r.backend == Backend::HIP_RT;
    return info;
  }
  throw std::runtime_error("Cycles device unavailable");
}

void render(const Request &r) {
  SessionParams params;
  params.samples = r.samples;
  params.headless = false;
  params.background = true;
  params.use_auto_tile = false;
  params.use_resolution_divider = false;
  params.device = selected(r);
  Session session(params, SceneParams());
  if (session.progress.get_error()) throw std::runtime_error(session.progress.get_error_message());
  if (session.device->info.type != params.device.type)
    throw std::runtime_error("Cycles did not activate the requested device");
#ifdef WITH_OPTIX
  if (params.device.type == DEVICE_OPTIX) {
    const auto *device = static_cast<OptiXDevice *>(session.device.get());
    unsigned int rt_version = 0;
    if (!(device->get_bvh_layout_mask(0) & BVH_LAYOUT_OPTIX) ||
        optixDeviceContextGetProperty(device->context, OPTIX_DEVICE_PROPERTY_RTCORE_VERSION,
                                      &rt_version, sizeof(rt_version)) != OPTIX_SUCCESS ||
        rt_version == 0)
      throw std::runtime_error("No OptiX hardware ray tracing on this GPU. Select CUDA or CPU.");
  }
#endif
  if (params.device.type == DEVICE_HIP) {
    // Verify the live implementation, not just the requested capability bit.
    const bool using_rt = (session.device->get_bvh_layout_mask(0) & BVH_LAYOUT_HIPRT) != 0;
    if (using_rt != (r.backend == Backend::HIP_RT))
      throw std::runtime_error("Cycles did not activate the requested Radeon traversal mode");
  }
  session.progress.set_cancel_callback([&] {
    if (r.update(r.user, nullptr, 0)) session.progress.set_cancel("View changed");
  });
  session.set_output_driver(make_unique<Pixels>(r, session.progress));
  setup(session.scene.get(), r);
  BufferParams buffer;
  buffer.width = buffer.full_width = r.width;
  buffer.height = buffer.full_height = r.height;
  session.reset(params, buffer);
  session.start();
  session.wait();
  if (session.progress.get_error()) throw std::runtime_error(session.progress.get_error_message());
}
} // namespace

#ifdef _WIN32
#  define UV_EXPORT __declspec(dllexport)
#else
#  define UV_EXPORT __attribute__((visibility("default")))
#endif

extern "C" UV_EXPORT int uv3d_cycles_probe_v6(const char *root, Backend backend,
                                             size_t index, Capabilities *out) noexcept {
  try {
    static std::once_flag init;
    std::call_once(init, [&] { log_init(nullptr); path_init(root); });
    const auto type = device_type(backend);
    if (type == DEVICE_NONE) return 0;
    for (const auto &info : Device::available_devices(DEVICE_MASK(type))) {
      if (info.type != type || index-- != 0) continue;
      *out = {};
      out->ordinal = info.num;
      out->driver = info.meets_driver_requirement;
      out->ray_tracing = info.use_hardware_raytracing;
      std::snprintf(out->name, sizeof(out->name), "%s", info.description.c_str());
#ifdef WITH_CUDA
      if (type == DEVICE_CUDA || type == DEVICE_OPTIX) {
        int major = 0, minor = 0;
        if (cuDeviceGetAttribute(&major, CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR, info.num) == CUDA_SUCCESS &&
            cuDeviceGetAttribute(&minor, CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR, info.num) == CUDA_SUCCESS)
          out->compute = major * 10 + minor;
      }
#endif
#ifdef WITH_HIP
      if (type == DEVICE_HIP) {
        hipDeviceProp_t prop{};
        if (hipGetDeviceProperties(&prop, info.num) == hipSuccess)
          std::snprintf(out->arch, sizeof(out->arch), "%s", prop.gcnArchName);
      }
#endif
      return 1;
    }
  } catch (...) { return -1; }
  return 0;
}

extern "C" UV_EXPORT int uv3d_cycles_render_v6(const Request *r, char *error, size_t capacity) noexcept {
  try {
    render(*r);
    return 0;
  } catch (const std::exception &e) {
    std::snprintf(error, capacity, "%s", e.what());
  } catch (...) {
    std::snprintf(error, capacity, "Unexpected Cycles error");
  }
  return 1;
}
